//! The bridge between GPUI and the core on tokio (01 §10). The thread of the interface only
//! awaits: commands run on the runtime, and events come back in batches.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Window};
use hp_core::ShutdownSignal;
use hp_domain::command::system::OperationCancel;
use hp_domain::command::{
    Caller, Command, CommandBus, Envelope, OperationOutcome, OperationRef, Reply, Request,
};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::event::{CoreEvent, OperationEvent};
use hp_domain::id::RequestId;
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;
use tokio_util::task::task_tracker::TaskTrackerToken;

use super::agents::AgentsStore;
use super::engines::EnginesStore;
use super::extensions::ExtensionsStore;
use super::profiles::ProfilesStore;
use super::proxies::{Checked, ProxiesStore};
use super::settings_store::SettingsStore;
use super::updates::UpdatesStore;
use super::{Ui, window};

/// The core reads at once; silence for this long means it is stuck.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// After every piece of news the next one is collected for this long, so that a burst does not
/// redraw without end.
const BATCH: Duration = Duration::from_millis(80);

#[derive(Clone)]
pub struct CoreLink {
    runtime: Handle,
    bus: Arc<dyn CommandBus>,
    shutdown: ShutdownSignal,
}

impl CoreLink {
    pub fn new(runtime: Handle, bus: Arc<dyn CommandBus>, shutdown: ShutdownSignal) -> Self {
        Self {
            runtime,
            bus,
            shutdown,
        }
    }

    /// Runs `work` on the runtime of the core. `None` means it panicked.
    pub fn run<T, W>(&self, work: W) -> impl Future<Output = Option<T>> + use<T, W>
    where
        T: Send + 'static,
        W: Future<Output = T> + Send + 'static,
    {
        let work = self.runtime.spawn(work);
        async move {
            work.await
                .inspect_err(|e| tracing::error!(error = %e, "a task of the core failed"))
                .ok()
        }
    }

    /// Sends a command that is answered at once and gives its typed answer.
    pub fn call<R: Request + Into<Command>>(
        &self,
        request: R,
    ) -> impl Future<Output = Result<R::Output, CommandError>> + use<R> {
        let is_change = !R::META.read_only && !R::META.slow;
        self.ask(request, is_change.then(|| self.hold()))
    }

    /// The same with a change that takes a while and must be whole when the program ends.
    pub fn call_to_the_end<R: Request + Into<Command>>(
        &self,
        request: R,
    ) -> impl Future<Output = Result<R::Output, CommandError>> + use<R> {
        self.ask(request, Some(self.hold()))
    }

    fn ask<R: Request + Into<Command>>(
        &self,
        request: R,
        // The core does not end before a change is answered.
        change: Option<TaskTrackerToken>,
    ) -> impl Future<Output = Result<R::Output, CommandError>> + use<R> {
        let bus = Arc::clone(&self.bus);
        let envelope = envelope(request);
        // A list of ten thousand profiles is decoded here as well, away from the window.
        let answer = self.run(async move {
            let _change = change;
            let answer = bus.dispatch(envelope);
            // A change is waited for: it may be saved however long that takes, and whoever breaks it
            // off stops what has to follow it.
            if R::META.slow || !R::META.read_only {
                return decode::<R>(answer.await?);
            }
            match tokio::time::timeout(ANSWER_TIMEOUT, answer).await {
                Ok(reply) => decode::<R>(reply?),
                Err(_elapsed) => Err(CommandError::new(
                    ErrorCode::Timeout,
                    [("command", R::NAME)],
                )),
            }
        });
        async move { answer.await.unwrap_or_else(|| Err(internal(R::NAME))) }
    }

    /// Starts something long. The answer comes at its end; `None` when it has been stopped.
    pub fn operate<R: Request + Into<Command>>(
        &self,
        request: R,
    ) -> (
        Watching,
        impl Future<Output = Result<Option<R::Output>, CommandError>> + use<R>,
    ) {
        let bus = Arc::clone(&self.bus);
        let envelope = envelope(request);
        let (share, shown) = watch::channel(None);
        let watching = Watching {
            share: shown,
            stop: CancellationToken::new(),
        };
        let stop = watching.stop.clone();
        let answer = self.run(async move {
            match follow(&*bus, envelope, &share, &stop).await? {
                OperationOutcome::Succeeded(value) => decode::<R>(Reply::Done(value)).map(Some),
                OperationOutcome::Failed(error) => Err(error),
                OperationOutcome::Cancelled => Ok(None),
            }
        });
        let answer = async move { answer.await.unwrap_or_else(|| Err(internal(R::NAME))) };
        (watching, answer)
    }

    /// See [`ShutdownSignal::hold`].
    pub fn hold(&self) -> TaskTrackerToken {
        self.shutdown.hold()
    }

    /// Asks the core to shut down; [`Self::ends`] and [`Self::stopped`] tell when it does and when
    /// it has.
    pub fn quit(&self, caller: Caller) {
        let link = self.clone();
        self.runtime
            .spawn(async move { hp_core::quit(&*link.bus, &link.shutdown, caller).await });
    }

    /// The same for when the program is gone as soon as this returns.
    #[allow(
        clippy::disallowed_methods,
        reason = "the system ends the program, and there is no window to hold up any more"
    )]
    pub fn quit_now(&self) {
        self.runtime.block_on(async {
            hp_core::quit(&*self.bus, &self.shutdown, Caller::System).await;
            self.shutdown.wait().await;
        });
    }

    pub fn has_stopped(&self) -> bool {
        self.shutdown.is_triggered()
    }

    /// Waits until the core begins to shut down, whoever asked it to.
    pub fn ends(&self) -> impl Future<Output = Option<()>> + use<> {
        let shutdown = self.shutdown.clone();
        self.run(async move { shutdown.begins().await })
    }

    /// The same, and then the program goes from this computer.
    #[cfg(target_os = "macos")]
    pub fn remove(&self, with_data: bool) {
        let after = hp_core::AfterQuit::Remove { with_data };
        self.shutdown.follow_with(after);
        self.quit(Caller::Ui);
    }

    /// Waits until the core has shut down.
    pub fn stopped(&self) -> impl Future<Output = Option<()>> + use<> {
        let shutdown = self.shutdown.clone();
        self.run(async move { shutdown.wait().await })
    }
}

/// How far something long is, and a way to stop it.
pub struct Watching {
    /// From nothing to everything; `None` while nobody can tell. Closed at the end.
    pub share: watch::Receiver<Option<f32>>,
    pub stop: CancellationToken,
}

/// From the start of an operation to its end.
async fn follow(
    bus: &dyn CommandBus,
    envelope: Envelope,
    share: &watch::Sender<Option<f32>>,
    stop: &CancellationToken,
) -> Result<OperationOutcome, CommandError> {
    /// Gigabytes on a slow disk take their time.
    const LONGEST: Duration = Duration::from_hours(24);
    let name = envelope.command.name();
    let mut events = bus.subscribe();
    let Reply::Started(OperationRef { op_id, .. }) = bus.dispatch(envelope).await? else {
        return Err(internal(name.as_str()));
    };
    let mut ends = bus.wait(op_id, LONGEST);
    let mut is_stopped = false;
    let mut is_told = true;
    loop {
        tokio::select! {
            ended = &mut ends => return ended,
            () = stop.cancelled(), if !is_stopped => {
                is_stopped = true;
                bus.dispatch(self::envelope(OperationCancel { op_id })).await?;
            }
            event = events.recv(), if is_told => match event {
                Ok(CoreEvent::Operation(OperationEvent::Progress(progress)))
                    if progress.op_id == op_id =>
                {
                    share.send_replace(progress.fraction);
                }
                // What was missed is made up for by the next one.
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => is_told = false,
            }
        }
    }
}

fn envelope(request: impl Into<Command>) -> Envelope {
    Envelope {
        request_id: RequestId::new(),
        caller: Caller::Ui,
        command: request.into(),
        confirmed: true,
    }
}

fn internal(command: &str) -> CommandError {
    CommandError::new(ErrorCode::Internal, [("command", command)])
}

fn decode<R: Request>(reply: Reply) -> Result<R::Output, CommandError> {
    match reply {
        Reply::Done(value) => serde_json::from_value(value).map_err(|e| {
            tracing::error!(command = R::NAME, error = %e, "cannot read the answer of the core");
            internal(R::NAME)
        }),
        Reply::Started(_) => Err(internal(R::NAME)),
    }
}

/// Sends a change to the core. A refusal is told with a toast; after success `then` gets the
/// answer, and the pages follow by themselves with the next event of the core.
pub fn send<R>(
    request: R,
    cx: &mut App,
    then: impl FnOnce(R::Output, &mut Window, &mut App) + 'static,
) where
    R: Request + Into<Command>,
{
    let answer = Ui::global(cx).core.call(request);
    cx.spawn(async move |cx| {
        let answer = answer.await;
        cx.update(|cx| match answer {
            Ok(output) => {
                window::with_window(cx, |window, cx| then(output, window, cx));
            }
            Err(error) => {
                let text = window::explain(&error, cx);
                window::tell_error(&text, cx);
            }
        });
    })
    .detach();
}

/// Keeps reads of the core from piling up: any number of wishes during a read become one more
/// read after it.
#[derive(Debug, Default)]
pub struct Turns {
    busy: bool,
    again: bool,
}

impl Turns {
    /// Whether to read now.
    pub fn begin(&mut self) -> bool {
        self.again = self.busy;
        !std::mem::replace(&mut self.busy, true)
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Call after a read. Whether to read once more.
    pub fn end(&mut self) -> bool {
        self.busy = false;
        std::mem::take(&mut self.again)
    }
}

/// What a batch of events means for the interface.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each names one thing to read again"
)]
#[derive(Debug, Default, PartialEq, Eq)]
struct News {
    settings_changed: bool,
    profiles_changed: bool,
    engines_changed: bool,
    sessions_changed: bool,
    routes_changed: bool,
    checked: Vec<Checked>,
    extensions_changed: bool,
    agents_changed: bool,
    update_changed: bool,
}

impl News {
    fn add(&mut self, event: CoreEvent) {
        match event {
            CoreEvent::SettingsChanged { .. } => self.settings_changed = true,
            CoreEvent::ProfilesChanged { .. } => self.profiles_changed = true,
            CoreEvent::EnginesChanged => self.engines_changed = true,
            CoreEvent::SessionsChanged => self.sessions_changed = true,
            CoreEvent::RoutesChanged => self.routes_changed = true,
            CoreEvent::RouteChecked { card, is_checking } => self.checked.push(Checked {
                card: *card,
                is_checking,
            }),
            CoreEvent::ExtensionsChanged => self.extensions_changed = true,
            CoreEvent::AgentsChanged => self.agents_changed = true,
            CoreEvent::UpdateChanged => self.update_changed = true,
            // Whoever has begun an operation follows it (`CoreLink::operate`).
            CoreEvent::Operation(_) => {}
        }
    }

    /// Events were lost: whatever could have changed is read again.
    fn assume_everything_changed(&mut self) {
        self.settings_changed = true;
        self.profiles_changed = true;
        self.engines_changed = true;
        self.sessions_changed = true;
        self.routes_changed = true;
        self.extensions_changed = true;
        self.agents_changed = true;
        self.update_changed = true;
    }
}

/// Follows the events of the core for as long as both run.
pub fn watch(cx: &mut App) {
    let link = Ui::global(cx).core.clone();
    let (batches, mut ready) = mpsc::unbounded_channel();
    link.runtime.spawn(collect(link.bus.subscribe(), batches));
    cx.spawn(async move |cx| {
        while let Some(news) = ready.recv().await {
            cx.update(|cx| tell(news, cx));
        }
    })
    .detach();
}

/// What comes after a pause is told at once: somebody may have pressed a button and looks at it.
async fn collect(mut events: broadcast::Receiver<CoreEvent>, batches: mpsc::UnboundedSender<News>) {
    loop {
        let mut news = News::default();
        match events.recv().await {
            Ok(event) => news.add(event),
            Err(RecvError::Lagged(_)) => news.assume_everything_changed(),
            Err(RecvError::Closed) => return,
        }
        loop {
            match events.try_recv() {
                Ok(event) => news.add(event),
                Err(TryRecvError::Lagged(_)) => news.assume_everything_changed(),
                // A closed channel is noticed by the next wait.
                Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            }
        }
        if batches.send(news).is_err() {
            return;
        }
        tokio::time::sleep(BATCH).await;
    }
}

fn tell(news: News, cx: &mut App) {
    if news.settings_changed {
        let settings = Ui::global(cx).settings.clone();
        settings.update(cx, SettingsStore::refresh);
    }
    if news.profiles_changed {
        let profiles = Ui::global(cx).profiles.clone();
        profiles.update(cx, ProfilesStore::refresh);
    } else if news.sessions_changed {
        let profiles = Ui::global(cx).profiles.clone();
        profiles.update(cx, ProfilesStore::refresh_sessions);
    }
    // A browser tells how many profiles need it.
    if news.engines_changed || news.profiles_changed {
        let engines = Ui::global(cx).engines.clone();
        engines.update(cx, EnginesStore::refresh);
    }
    // A proxy tells how many profiles go through it.
    if news.routes_changed || news.profiles_changed {
        let proxies = Ui::global(cx).proxies.clone();
        proxies.update(cx, ProxiesStore::refresh);
    } else if !news.checked.is_empty() {
        let proxies = Ui::global(cx).proxies.clone();
        proxies.update(cx, |proxies, cx| proxies.learn_checks(news.checked, cx));
    }
    if news.extensions_changed {
        let extensions = Ui::global(cx).extensions.clone();
        extensions.update(cx, ExtensionsStore::refresh);
    }
    if news.agents_changed {
        let agents = Ui::global(cx).agents.clone();
        agents.update(cx, AgentsStore::refresh);
    }
    if news.update_changed {
        let updates = Ui::global(cx).updates.clone();
        updates.update(cx, UpdatesStore::refresh);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use hp_domain::command::BusFuture;
    use hp_domain::command::extensions::ExtensionCheckUpdates;
    use hp_domain::command::profiles::ProfileRestore;
    use hp_domain::command::registry::CommandName;
    use hp_domain::command::system::SystemReport;
    use hp_domain::id::OperationId;

    use super::*;

    /// A core that behaves in one given way.
    enum FakeCore {
        Answers(serde_json::Value),
        Panics,
        NeverAnswers,
    }

    impl CommandBus for FakeCore {
        #[allow(clippy::panic, reason = "the point of the fake")]
        fn dispatch(&self, _: Envelope) -> BusFuture<'_, Reply> {
            Box::pin(async move {
                match self {
                    Self::Answers(value) => Ok(Reply::Done(value.clone())),
                    Self::Panics => panic!("the core fell over"),
                    Self::NeverAnswers => std::future::pending().await,
                }
            })
        }

        fn wait(&self, _: OperationId, _: Duration) -> BusFuture<'_, OperationOutcome> {
            Box::pin(std::future::pending())
        }

        fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
            broadcast::channel(1).1
        }
    }

    fn link(core: FakeCore) -> CoreLink {
        CoreLink::new(Handle::current(), Arc::new(core), ShutdownSignal::default())
    }

    /// Needs a second for every change and writes down what it has done.
    #[derive(Default)]
    struct SlowCore {
        done: Mutex<Vec<CommandName>>,
        shutdown: ShutdownSignal,
    }

    impl CommandBus for SlowCore {
        fn dispatch(&self, envelope: Envelope) -> BusFuture<'_, Reply> {
            Box::pin(async move {
                let name = envelope.command.name();
                if name == CommandName::AppQuit {
                    self.shutdown.begin().await;
                } else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                self.done.lock().unwrap().push(name);
                Ok(Reply::Done(serde_json::json!({})))
            })
        }

        fn wait(&self, _: OperationId, _: Duration) -> BusFuture<'_, OperationOutcome> {
            Box::pin(std::future::pending())
        }

        fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
            broadcast::channel(1).1
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_core_ends_after_the_changes_it_was_asked_for_before() {
        let slow = Arc::new(SlowCore::default());
        let bus = Arc::clone(&slow) as Arc<dyn CommandBus>;
        let core = CoreLink::new(Handle::current(), bus, slow.shutdown.clone());
        // Nobody waits for the answer: the window is gone.
        drop(core.call(ProfileRestore::default()));
        core.quit(Caller::Ui);
        tokio::time::sleep(Duration::from_secs(2)).await;
        let done = slow.done.lock().unwrap().clone();
        assert_eq!(done, [CommandName::ProfileRestore, CommandName::AppQuit]);
    }

    #[test]
    fn wishes_during_a_read_become_one_more_read() {
        let mut turns = Turns::default();
        assert!(turns.begin());
        assert!(!turns.begin());
        assert!(!turns.begin());
        assert!(turns.end());
        assert!(turns.begin());
        assert!(!turns.end());
    }

    #[tokio::test]
    async fn an_answer_arrives_with_its_type() {
        let core = link(FakeCore::Answers(serde_json::json!({ "text": "fine" })));
        assert_eq!(core.call(SystemReport {}).await.unwrap().text, "fine");
    }

    #[tokio::test]
    async fn a_panic_or_nonsense_in_the_core_becomes_an_error() {
        for core in [FakeCore::Panics, FakeCore::Answers(serde_json::json!(5))] {
            let error = link(core).call(SystemReport {}).await.unwrap_err();
            assert_eq!(error.code, ErrorCode::Internal);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_core_is_not_waited_for_longer_than_ten_seconds() {
        let started = tokio::time::Instant::now();
        let core = link(FakeCore::NeverAnswers);
        let error = core.call(SystemReport {}).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Timeout);
        assert_eq!(started.elapsed().as_secs(), 10);
    }

    /// A change that was told to have failed would be made once more.
    #[tokio::test(start_paused = true)]
    async fn a_download_and_a_change_may_take_their_time() {
        let core = link(FakeCore::NeverAnswers);
        let hour = Duration::from_secs(3600);
        let download = core.call(ExtensionCheckUpdates {});
        assert!(tokio::time::timeout(hour, download).await.is_err());
        let change = core.call(ProfileRestore::default());
        assert!(tokio::time::timeout(hour, change).await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_of_events_becomes_one_piece_of_news() {
        let (events, received) = broadcast::channel(1000);
        let (batches, mut ready) = mpsc::unbounded_channel();
        tokio::spawn(collect(received, batches));
        for revision in 0..500 {
            events
                .send(CoreEvent::SettingsChanged { revision })
                .unwrap();
        }
        assert!(ready.recv().await.unwrap().settings_changed);
        tokio::time::sleep(BATCH * 3).await;
        assert!(ready.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_event_is_told_at_once_and_what_follows_together() {
        let (events, received) = broadcast::channel(1000);
        let (batches, mut ready) = mpsc::unbounded_channel();
        tokio::spawn(collect(received, batches));
        let started = tokio::time::Instant::now();
        events.send(CoreEvent::SessionsChanged).unwrap();
        assert!(ready.recv().await.unwrap().sessions_changed);
        assert_eq!(started.elapsed(), Duration::ZERO);
        for revision in 0..500 {
            events
                .send(CoreEvent::SettingsChanged { revision })
                .unwrap();
        }
        let news = ready.recv().await.unwrap();
        assert!(news.settings_changed && !news.sessions_changed);
        assert_eq!(started.elapsed(), BATCH);
        tokio::time::sleep(BATCH * 3).await;
        assert!(ready.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn lost_events_count_as_changes_of_everything() {
        let (events, received) = broadcast::channel(2);
        for _ in 0..10 {
            events.send(CoreEvent::EnginesChanged).unwrap();
        }
        let (batches, mut ready) = mpsc::unbounded_channel();
        tokio::spawn(collect(received, batches));
        assert!(ready.recv().await.unwrap().settings_changed);
    }
}
