//! Questions of agents to the person (06 §5). A call waits for its answer for a while; when it
//! has to give up, the same call finds the answer later.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hp_domain::agent::Ask;
use hp_domain::{AgentId, AskId};
use hp_platform::sync::lock;
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout};

/// Clients break a call off after a minute.
const WAITS_IN_CALL: Duration = Duration::from_secs(50);
/// How long a question stays on the screen.
pub const LIVES: Duration = Duration::from_secs(300);
/// How long an answer waits for the agent to come back for it, and how long a no is not forgotten.
const KEPT: Duration = Duration::from_secs(600);
/// An agent that asks more than this has lost its way.
const MOST: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    None,
    Yes,
    No,
}

/// `SHA-256` of all the parameters of a call. A yes to one password is no yes to another, though
/// the question shows neither.
pub type Mark = [u8; 32];

struct Pending {
    ask: Ask,
    mark: Mark,
    answer: watch::Sender<Answer>,
    until: Instant,
}

/// What makes two questions one and the same: whatever the person sees of them.
fn seen(ask: &Ask) -> (AgentId, &str, Option<&str>, &Value) {
    let site = ask.site.as_deref();
    (ask.agent_id, &ask.command, site, &ask.params)
}

/// What has come of a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    Yes,
    No,
    /// Nobody has answered yet; the question stays.
    NotYet,
    /// Nobody has answered, and the question is gone.
    TooLate,
    TooMany,
}

fn still_good(some: &Mutex<Vec<Arc<Pending>>>) -> MutexGuard<'_, Vec<Arc<Pending>>> {
    let mut some = lock(some);
    some.retain(|pending| pending.until > Instant::now());
    some
}

#[derive(Default)]
pub struct Asks {
    all: Mutex<Vec<Arc<Pending>>>,
    /// Those the person has said no to, whether the agent has heard it or not.
    refused: Mutex<Vec<Arc<Pending>>>,
}

impl Asks {
    fn all(&self) -> MutexGuard<'_, Vec<Arc<Pending>>> {
        still_good(&self.all)
    }

    /// What waits for the person now, the oldest first.
    pub fn open(&self) -> Vec<Ask> {
        let all = self.all();
        let open = all
            .iter()
            .filter(|pending| *pending.answer.borrow() == Answer::None);
        open.map(|pending| pending.ask.clone()).collect()
    }

    /// Asks the person, or goes on waiting for the answer to the same question. `changed` hears
    /// when it is there to be seen, and when nobody waits for it any more.
    pub async fn ask(&self, mut ask: Ask, mark: Mark, changed: impl Fn() + Send + 'static) -> Told {
        let pending = {
            let mut all = self.all();
            let same =
                |pending: &&Arc<Pending>| pending.mark == mark && seen(&pending.ask) == seen(&ask);
            if let Some(known) = all.iter().find(same) {
                Arc::clone(known)
            } else {
                let theirs = |pending: &&Arc<Pending>| pending.ask.agent_id == ask.agent_id;
                if all.iter().filter(theirs).count() >= MOST {
                    return Told::TooMany;
                }
                let refused = still_good(&self.refused);
                ask.is_again = refused.iter().any(|old| seen(&old.ask) == seen(&ask));
                drop(refused);
                let new = Arc::new(Pending {
                    ask,
                    mark,
                    answer: watch::Sender::new(Answer::None),
                    until: Instant::now() + LIVES,
                });
                all.push(Arc::clone(&new));
                drop(all);
                changed();
                let until = new.until;
                tokio::spawn(async move {
                    sleep_until(until).await;
                    changed();
                });
                new
            }
        };
        let mut answer = pending.answer.subscribe();
        let left = pending.until.saturating_duration_since(Instant::now());
        let answered = answer.wait_for(|answer| *answer != Answer::None);
        let told = match timeout(left.min(WAITS_IN_CALL), answered).await {
            Ok(Ok(answer)) => *answer,
            _ => Answer::None,
        };
        match told {
            // One word is for one call: the same call beside this one may have had it.
            Answer::Yes if self.take(pending.ask.id) => Told::Yes,
            Answer::No => {
                self.take(pending.ask.id);
                Told::No
            }
            Answer::None if pending.until <= Instant::now() => Told::TooLate,
            Answer::Yes | Answer::None => Told::NotYet,
        }
    }

    /// Takes a question away together with its answer. `false`: it is gone already.
    fn take(&self, id: AskId) -> bool {
        let mut all = self.all();
        let place = all.iter().position(|pending| pending.ask.id == id);
        place.map(|place| all.remove(place)).is_some()
    }

    /// `None`: nobody waits for this any more.
    pub fn answer(&self, id: AskId, is_allowed: bool) -> Option<Ask> {
        let mut all = self.all();
        let place = all
            .iter()
            .position(|pending| pending.ask.id == id && *pending.answer.borrow() == Answer::None)?;
        let known = Arc::clone(&all[place]);
        // The agent may come back for it a little later.
        let answered = Arc::new(Pending {
            ask: known.ask.clone(),
            mark: known.mark,
            answer: known.answer.clone(),
            until: Instant::now() + KEPT,
        });
        let mut refused = still_good(&self.refused);
        // Only the last word counts.
        refused.retain(|old| seen(&old.ask) != seen(&known.ask));
        if !is_allowed {
            refused.push(Arc::clone(&answered));
        }
        drop(refused);
        all[place] = answered;
        let word = if is_allowed { Answer::Yes } else { Answer::No };
        known.answer.send_replace(word);
        Some(known.ask.clone())
    }

    /// Nobody answers an agent that has been shown out, or anybody when the door is closed.
    pub fn forget(&self, agent: Option<AgentId>) {
        let mut all = self.all();
        all.retain(|pending| {
            let is_theirs = agent.is_none_or(|agent| pending.ask.agent_id == agent);
            if is_theirs {
                pending.answer.send_replace(Answer::No);
            }
            !is_theirs
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use hp_domain::profile::AgentName;
    use serde_json::json;

    use super::*;

    fn ask(agent_id: AgentId) -> Ask {
        Ask {
            id: AskId::new(),
            agent_id,
            agent: AgentName::new("Claude").unwrap(),
            command: "trash_empty".to_owned(),
            profile_ids: Vec::new(),
            site: None,
            params: json!({}),
            asked_at: 0,
            until: 0,
            can_remember: false,
            is_again: false,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_same_call_finds_the_answer_later_and_only_once() {
        let (asks, agent) = (Asks::default(), AgentId::new());
        let again = || asks.ask(ask(agent), [1; 32], || {});
        assert_eq!(again().await, Told::NotYet);
        assert_eq!(again().await, Told::NotYet);
        let open = asks.open();
        assert_eq!(open.len(), 1);
        assert!(asks.answer(open[0].id, true).is_some());
        assert!(asks.answer(open[0].id, false).is_none());
        assert_eq!(asks.open(), []);
        assert_eq!(again().await, Told::Yes);
        assert_eq!(again().await, Told::NotYet);
        assert_ne!(asks.open()[0].id, open[0].id);
    }

    #[tokio::test(start_paused = true)]
    async fn one_word_is_for_one_of_two_calls() {
        for (word, wanted) in [(true, [Told::Yes, Told::NotYet]), (false, [Told::No; 2])] {
            let (asks, agent) = (Asks::default(), AgentId::new());
            let call = || asks.ask(ask(agent), [1; 32], || {});
            let answers = async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                asks.answer(asks.open()[0].id, word)
            };
            let (first, second, _) = tokio::join!(call(), call(), answers);
            assert_eq!([first, second], wanted);
            assert_eq!(asks.open(), []);
        }
    }

    /// The page has gone elsewhere, or a newer version waits: that has nobody said yes to.
    #[tokio::test(start_paused = true)]
    async fn a_yes_is_only_for_what_the_person_has_seen() {
        let (asks, agent) = (Asks::default(), AgentId::new());
        let on = |site: &str, version: &str| Ask {
            site: Some(site.to_owned()),
            params: json!({ "version": version }),
            ..ask(agent)
        };
        let again = |site, version| asks.ask(on(site, version), [1; 32], || {});
        assert_eq!(again("https://a.example", "1").await, Told::NotYet);
        asks.answer(asks.open()[0].id, true).unwrap();
        for (site, version) in [("https://b.example", "1"), ("https://a.example", "2")] {
            assert_eq!(again(site, version).await, Told::NotYet, "{site} {version}");
        }
        let sites = asks.open().into_iter().map(|ask| ask.site.unwrap());
        let sites: Vec<_> = sites.collect();
        assert_eq!(sites, ["https://b.example", "https://a.example"]);
        assert_eq!(again("https://a.example", "1").await, Told::Yes);
    }

    /// Whoever repeats it until the person gives in does not call them every time.
    #[tokio::test(start_paused = true)]
    async fn a_question_that_was_refused_comes_back_without_a_call() {
        let (asks, agent) = (Asks::default(), AgentId::new());
        let on = |site: &str| Ask {
            site: Some(site.to_owned()),
            ..ask(agent)
        };
        let comes = async |site: &str, mark: u8, is_allowed: bool| {
            let soon = Duration::from_millis(1);
            let _ = timeout(soon, asks.ask(on(site), [mark; 32], || {})).await;
            let open = asks.open().remove(0);
            asks.answer(open.id, is_allowed).unwrap();
            let told = asks.ask(on(site), [mark; 32], || {}).await;
            assert_eq!(told == Told::Yes, is_allowed);
            open.is_again
        };
        assert!(!comes("https://a.example", 1, true).await);
        assert!(!comes("https://a.example", 1, false).await);
        // What the person sees is the same, whatever else is in it.
        assert!(comes("https://a.example", 2, false).await);
        assert!(!comes("https://b.example", 1, false).await);
        // They have changed their mind.
        assert!(comes("https://a.example", 1, true).await);
        assert!(!comes("https://a.example", 1, false).await);
        tokio::time::sleep(KEPT).await;
        assert!(!comes("https://a.example", 1, false).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_question_does_not_wait_for_ever() {
        let (asks, agent) = (Asks::default(), AgentId::new());
        let mut told = Vec::new();
        for _ in 0..6 {
            told.push(asks.ask(ask(agent), [1; 32], || {}).await);
        }
        assert_eq!((told[0], told[5]), (Told::NotYet, Told::TooLate));
        assert_eq!(asks.open(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_a_question_is_told_though_nobody_waits_for_it() {
        let (asks, count) = (Asks::default(), Arc::new(AtomicUsize::new(0)));
        let hears = Arc::clone(&count);
        let changed = move || {
            hears.fetch_add(1, Ordering::Relaxed);
        };
        let told = asks.ask(ask(AgentId::new()), [1; 32], changed).await;
        assert_eq!((told, count.load(Ordering::Relaxed)), (Told::NotYet, 1));
        tokio::time::sleep(LIVES).await;
        assert_eq!((asks.open(), count.load(Ordering::Relaxed)), (vec![], 2));
    }

    #[tokio::test(start_paused = true)]
    async fn an_agent_that_is_shown_out_is_refused() {
        let (asks, agent) = (Asks::default(), AgentId::new());
        let waits = asks.ask(ask(agent), [1; 32], || {});
        let forgets = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            asks.forget(Some(agent));
        };
        assert_eq!(tokio::join!(waits, forgets).0, Told::No);
        for number in 0..u8::try_from(MOST).unwrap() {
            let waits = asks.ask(ask(agent), [number; 32], || {});
            let _ = timeout(Duration::from_millis(1), waits).await;
        }
        let one_more = asks.ask(ask(agent), [u8::MAX; 32], || {}).await;
        assert_eq!(one_more, Told::TooMany);
    }
}
