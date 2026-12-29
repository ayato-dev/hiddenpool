//! What each command does.

use std::fmt::Display;
use std::sync::Arc;

use hp_domain::backup::CopyKind;
use hp_domain::command::app::AppAutostartSet;
use hp_domain::command::engines::{
    EngineCancel, EngineCheck, EngineInstall, EnginePause, EngineRemove,
};
use hp_domain::command::fingerprints::{FingerprintOutput, PresetRename};
use hp_domain::command::profiles::{
    Changed, GroupCreate, ProfilesOutput, StageCreate, StageDelete, TagRename,
};
use hp_domain::command::registry::CommandName;
use hp_domain::command::settings::{SettingsGeneralGet, SettingsGeneralSet};
use hp_domain::command::system::{
    OperationCancel, OperationGet, StorageUsageOutput, SystemReportOutput, SystemSnapshotOutput,
    SystemStatusOutput,
};
use hp_domain::command::{Ack, Caller, Command, OperationOutcome, OperationRef, Reply};
use hp_domain::error::{CommandError, HasErrorCode};
use hp_domain::event::{CoreEvent, OperationProgress, ProgressDetail, StepKind};
use hp_domain::id::OperationId;
use hp_domain::profile::LaunchMode;
use hp_domain::session::SessionState;
use hp_domain::{ProfileId, RouteId};
use hp_store::StoreError;
use serde::Serialize;

use super::{Core, unknown_operation};
use crate::app_env::AppEnv;
use crate::error::{CoreError, command_error, page_error};
use crate::pages::{PagesError, Task, patience};
use crate::seal::Hears;
use crate::transfer::TransferProblem;
use crate::updates::AfterQuit;

fn done<T: Serialize>(output: &T) -> Result<Reply, CommandError> {
    serde_json::to_value(output)
        .map(Reply::Done)
        .map_err(|e| command_error(&CoreError::from(e)))
}

async fn answer<T, E>(work: impl Future<Output = Result<T, E>>) -> Result<Reply, CommandError>
where
    T: Serialize,
    E: HasErrorCode + Display,
{
    done(&work.await.map_err(|e| command_error(&e))?)
}

/// The answer of a page. The work is made and kept apart from the other commands: all of them
/// together would not fit into the stack of a thread.
async fn paged<P, T, W>(
    pages: Result<P, PagesError>,
    work: impl FnOnce(P) -> W,
) -> Result<Reply, CommandError>
where
    T: Serialize,
    W: Future<Output = Result<T, PagesError>>,
{
    let done_with = async { Box::pin(work(pages?)).await };
    done(&done_with.await.map_err(|error| page_error(&error))?)
}

async fn acked<E>(work: impl Future<Output = Result<(), E>>) -> Result<Ack, E> {
    work.await.map(|()| Ack {})
}

async fn counted<E>(work: impl Future<Output = Result<usize, E>>) -> Result<Changed, E> {
    work.await.map(|count| Changed { count })
}

#[allow(clippy::cast_precision_loss, reason = "a part of a whole for a stripe")]
fn moved(op_id: OperationId, done: u64, total: u64) -> OperationProgress {
    OperationProgress {
        op_id,
        step: StepKind::Transfer,
        step_index: 0,
        step_count: 1,
        fraction: (total > 0).then(|| (done as f32 / total as f32).min(1.)),
        detail: ProgressDetail::Bytes { done, total },
    }
}

impl Core {
    #[allow(clippy::too_many_lines, reason = "one arm for each command")]
    pub(super) async fn execute(
        &self,
        caller: &Caller,
        command: Command,
    ) -> Result<Reply, CommandError> {
        #[cfg(feature = "test-support")]
        self.before_handler(command.name()).await;
        let store = &self.inner.store;
        let profiles = &self.inner.profiles;
        let engines = &self.inner.engines;
        let sessions = &self.inner.sessions;
        let routes = &self.inner.routes;
        let subscriptions = &self.inner.subscriptions;
        let extensions = &self.inner.extensions;
        let agents = &self.inner.agents;
        let closed = |ids: &[_]| {
            let closed = sessions.make_sure_closed(ids);
            closed.map_err(|e| command_error(&e))
        };
        let at = |id| sessions.pages(id, caller);
        let make_sure_no_other = |ids: &[ProfileId]| {
            let refused = sessions.make_sure_no_other_agent(ids, caller);
            refused.map_err(|error| page_error(&error))
        };
        let name = command.name();
        match command {
            Command::SystemStatus(_) => self.system_status().await,
            Command::SystemSnapshot(_) => self.system_snapshot().await,
            Command::SettingsGeneralGet(SettingsGeneralGet {}) => {
                done(&self.inner.settings.view().await)
            }
            Command::SettingsGeneralSet(request) => self.settings_set(request).await,
            Command::OperationGet(OperationGet { op_id }) => match self.inner.registry.get(op_id) {
                Some(info) => done(&info),
                None => Err(unknown_operation(op_id)),
            },
            Command::OperationCancel(OperationCancel { op_id }) => {
                // A finished, expired or unknown operation is not an error for the one who
                // cancels: the wanted state is reached.
                self.inner.registry.cancel(op_id);
                done(&Ack {})
            }
            Command::SystemReport(_) => {
                let settings = self.inner.settings.view().await;
                let text = self.with_env(move |env| env.report(&settings)).await?;
                done(&SystemReportOutput { text })
            }
            Command::StorageUsage(_) => {
                let folders = self.with_env(AppEnv::storage_usage).await?;
                done(&StorageUsageOutput { folders })
            }
            Command::AppAutostartGet(_) => {
                let view = self.with_env(AppEnv::autostart).await?;
                done(&view.map_err(|e| command_error(&CoreError::from(e)))?)
            }
            Command::AppAutostartSet(AppAutostartSet { enabled }) => {
                let view = self.with_env(move |env| env.set_autostart(enabled)).await?;
                done(&view.map_err(|e| command_error(&CoreError::from(e)))?)
            }
            Command::AppQuit(_) => self.app_quit(caller).await,
            Command::BackupList(_) => {
                let copies = self.with_env(|env| hp_store::copies(&env.roots.data));
                done(&copies.await?)
            }
            Command::BackupMake(_) => {
                let data = &self.inner.env.roots.data;
                answer(acked(store.back_up(data, CopyKind::Daily))).await
            }
            Command::BackupRestore(request) => {
                self.make_sure_idle().map_err(|e| command_error(&e))?;
                let wanted =
                    self.with_env(move |env| hp_store::want_back(&env.roots.data, &request.name));
                wanted.await?.map_err(|e| command_error(&e))?;
                self.end_with(AfterQuit::Restart);
                done(&Ack {})
            }
            Command::UpdateStatus(_) => done(&self.inner.updates.state()),
            Command::UpdateCheck(_) => done(&Box::pin(self.inner.updates.check()).await),
            Command::UpdateInstall(_) => {
                let (looks, ends) = (self.weak(), self.weak());
                let needed_by = move || {
                    let core = looks.upgrade();
                    async move { core?.needed_by().await }
                };
                self.inner.updates.install(needed_by, move |after| {
                    if let Some(core) = ends.upgrade() {
                        core.end_with(after);
                    }
                });
                done(&Ack {})
            }
            Command::UpdateCancel(request) => {
                let cancelled = self.inner.updates.cancel(request.skip);
                let answered = answer(acked(cancelled)).await?;
                let revision = self.inner.settings.view().await.revision;
                self.publish(CoreEvent::SettingsChanged { revision });
                Ok(answered)
            }
            Command::ProfileList(request) => {
                let states = sessions.list().into_iter();
                let states = states.map(|session| (session.profile_id, session.state.run_state()));
                answer(profiles.list(request, &states.collect())).await
            }
            Command::SessionList(_) => done(&sessions.list()),
            Command::ProfileLaunch(mut request) => {
                if matches!(caller, Caller::Mcp { .. }) {
                    request.launch_mode.get_or_insert(LaunchMode::Managed);
                }
                answer(sessions.launch(request, caller)).await
            }
            Command::ProfileReroute(request) => {
                make_sure_no_other(&request.profile_ids)?;
                // The profiles may have got another proxy.
                self.change(sessions.reroute(request)).await
            }
            Command::ProfileStop(request) => {
                make_sure_no_other(&request.profile_ids)?;
                sessions.stop(&request.profile_ids, request.force);
                done(&Ack {})
            }
            Command::TabList(request) => paged(at(request.profile_id), Task::tabs).await,
            Command::TabOpen(request) => {
                paged(at(request.profile_id), |task| task.open_tab(request)).await
            }
            Command::TabActivate(request) => {
                paged(at(request.profile_id), |task| task.activate_tab(request)).await
            }
            Command::TabClose(request) => {
                paged(at(request.profile_id), |task| task.close_tab(request)).await
            }
            Command::PageNavigate(request) => {
                paged(at(request.place.profile_id), |task| task.navigate(request)).await
            }
            Command::PageGo(request) => {
                paged(at(request.place.profile_id), |task| task.go(request)).await
            }
            Command::PageSnapshot(request) => {
                paged(at(request.place.profile_id), |task| task.snapshot(request)).await
            }
            Command::PageText(request) => {
                paged(at(request.place.profile_id), |task| task.text(request)).await
            }
            Command::PageScreenshot(request) => {
                paged(at(request.place.profile_id), |task| task.picture(request)).await
            }
            Command::PageClick(request) => {
                paged(at(request.place.profile_id), |task| task.click(request)).await
            }
            Command::PageType(request) => {
                paged(at(request.place.profile_id), |task| {
                    task.write_text(request)
                })
                .await
            }
            Command::PagePressKey(request) => {
                paged(at(request.place.profile_id), |task| task.press(request)).await
            }
            Command::PageSelect(request) => {
                paged(at(request.place.profile_id), |task| task.select(request)).await
            }
            Command::PageHover(request) => {
                paged(at(request.place.profile_id), |task| task.hover(request)).await
            }
            Command::PageScroll(request) => {
                paged(at(request.place.profile_id), |task| task.scroll(request)).await
            }
            Command::PageDrag(request) => {
                paged(at(request.place.profile_id), |task| task.drag(request)).await
            }
            Command::PageWaitFor(request) => {
                paged(at(request.place.profile_id), |task| task.wait_for(request)).await
            }
            Command::PageEvaluate(request) => {
                paged(at(request.place.profile_id), |task| task.evaluate(request)).await
            }
            Command::DialogRespond(request) => {
                paged(at(request.place.profile_id), |task| task.respond(request)).await
            }
            Command::AgentList(_) => answer(agents.list()).await,
            Command::AgentCreate(request) => answer(agents.create(request)).await,
            Command::AgentUpdate(request) => answer(agents.update(request)).await,
            Command::AgentRenew(request) => answer(agents.renew(request.agent_id)).await,
            Command::AgentDelete(request) => answer(acked(agents.delete(request.agent_id))).await,
            Command::AgentAnswer(request) => answer(acked(agents.answer(request))).await,
            Command::AgentJournal(request) => answer(agents.journal(request)).await,
            Command::AgentJournalClear(_) => answer(acked(agents.clear_journal())).await,
            Command::ProfileHandOver(request) => {
                paged(at(request.profile_id), |task| {
                    task.hand_over(request.reason.into())
                })
                .await
            }
            Command::ProfileWaitForPerson(request) => {
                let patience = patience(request.timeout_s);
                paged(at(request.profile_id), |task| async move {
                    Ok(task.pages.until_given_back(patience).await)
                })
                .await
            }
            Command::ProfileTake(request) => {
                let taken = sessions.take_pages(request.profile_id, request.is_taken);
                done(&taken.map_err(|error| page_error(&error))?)
            }
            Command::ProfileGet(request) => answer(store.profiles().get(request.profile_id)).await,
            Command::ProfileDataSize(request) => {
                answer(profiles.data_size(request.profile_ids)).await
            }
            Command::GroupList(_) => answer(store.groups().list()).await,
            Command::StageList(_) => answer(store.stages().list()).await,
            Command::TagList(_) => answer(store.profiles().tags()).await,
            Command::ProfileCreate(request) => self.change(profiles.create(request)).await,
            Command::ProfileUpdate(request) => {
                let updated = async {
                    let card = store.profiles().get(request.profile_id).await?;
                    // The data of an open disposable profile may be only in memory.
                    let is_other = request.patch.kind.is_some_and(|kind| kind != card.kind);
                    let held =
                        is_other.then(|| sessions.hold_all(&[card.id], &SessionState::Queued));
                    let _held = held.transpose()?;
                    profiles.update(request).await
                };
                self.change(updated).await
            }
            Command::ProfileBulkUpdate(request) => {
                let before = async {
                    let profiles = store.profiles().bulk_update(request).await?;
                    Ok::<_, StoreError>(ProfilesOutput { profiles })
                };
                self.change(before).await
            }
            Command::ProfileUpdateBrowser(request) => {
                answer(sessions.update_browsers(&request.profile_ids)).await
            }
            Command::ProfileRevert(request) => {
                let reverted = async {
                    store.profiles().revert(request).await?;
                    Ok::<_, StoreError>(Ack {})
                };
                self.change(reverted).await
            }
            Command::ProfileClone(request) => self.change(profiles.duplicate(request)).await,
            Command::ProfileTrash(request) => {
                let trashed = async {
                    // Nobody opens them on their way to the bin.
                    let held = sessions.hold_all(&request.profile_ids, &SessionState::Queued)?;
                    let trashed = profiles.trash(request.profile_ids).await?;
                    held.forget();
                    Ok::<_, CoreError>(trashed)
                };
                self.change(trashed).await
            }
            Command::ProfileRestore(request) => {
                self.change(profiles.restore(request.profile_ids)).await
            }
            Command::ProfilePurge(request) => {
                self.change(profiles.purge(request.profile_ids)).await
            }
            Command::ProfileExport(request) => {
                let transfer = self.inner.transfer.clone();
                let export = async move |hears| transfer.export(request, hears).await;
                Ok(self.begin(name, caller, export))
            }
            Command::ProfileImportLook(request) => {
                answer(Box::pin(self.inner.transfer.look(request))).await
            }
            Command::ProfileImport(request) => {
                let core = self.clone();
                let import = async move |hears| {
                    let done = core.inner.transfer.import(request, hears).await?;
                    core.bring_programs();
                    core.publish(CoreEvent::RoutesChanged);
                    core.publish_profiles();
                    Ok(done)
                };
                Ok(self.begin(name, caller, import))
            }
            Command::CookieList(request) => {
                answer(Box::pin(sessions.cookie_list(request, caller))).await
            }
            Command::CookieImport(request) => {
                answer(Box::pin(sessions.cookie_import(request, caller))).await
            }
            Command::CookieExport(request) => {
                answer(Box::pin(sessions.cookie_export(request, caller))).await
            }
            Command::CookieClear(request) => {
                answer(Box::pin(sessions.cookie_clear(request, caller))).await
            }
            Command::ExtensionList(_) => answer(extensions.list()).await,
            Command::ExtensionAdd(request) => answer(extensions.add(&request.source, caller)).await,
            Command::ExtensionCatalogue(_) => answer(extensions.catalogue()).await,
            Command::ExtensionCatalogueAdd(request) => {
                answer(extensions.add_ready(request, caller)).await
            }
            Command::ExtensionDelete(request) => {
                self.change(acked(extensions.delete(request.extension_ids)))
                    .await
            }
            Command::ExtensionCheckUpdates(_) => answer(extensions.check_updates()).await,
            Command::ExtensionAcceptUpdate(request) => {
                answer(extensions.accept_update(request)).await
            }
            Command::ExtensionSetCreate(request) => answer(extensions.create_set(request)).await,
            Command::ExtensionSetUpdate(request) => answer(extensions.update_set(request)).await,
            Command::ExtensionSetDelete(request) => {
                self.change(acked(extensions.delete_set(request.set_id)))
                    .await
            }
            Command::ProfileExtensions(request) => self.change(extensions.choose(request)).await,
            Command::ProfileCreateSealed(request) => {
                self.change(sessions.create_sealed(request)).await
            }
            Command::PasswordCheck(request) => {
                let good = sessions.check_password(&request);
                answer(async { good.await.map(|()| Ack {}) }).await
            }
            Command::ProfileSeal(request) => {
                closed(&request.profile_ids)?;
                answer(acked(sessions.seal(request))).await
            }
            Command::ProfilePassword(request) => {
                closed(&request.profile_ids)?;
                answer(acked(sessions.change_password(request))).await
            }
            Command::ProfileUnseal(request) => {
                closed(&request.profile_ids)?;
                answer(acked(sessions.unseal(request))).await
            }
            Command::ProfileUnlock(request) => self.change(sessions.unlock(request)).await,
            Command::ProfileLock(request) => {
                self.change(acked(sessions.lock(&request.profile_ids)))
                    .await
            }
            Command::FingerprintGet(request) => {
                let id = request.profile_id;
                let shown = async {
                    // Before the result: a check that ends in between must not look lost.
                    let checking = self.inner.sessions.checking(id);
                    let output = profiles.fingerprint(id).await?;
                    Ok::<_, CoreError>(FingerprintOutput { checking, ..output })
                };
                answer(shown).await
            }
            Command::DeviceModels(request) => answer(profiles.models(&request.engine)).await,
            Command::DeviceBuild(request) => answer(profiles.build_device(request)).await,
            Command::PresetList(_) => answer(store.presets().list()).await,
            Command::PresetCreate(request) => self.change(profiles.create_preset(request)).await,
            Command::PresetRename(PresetRename { preset_id, name }) => {
                self.change(store.presets().rename(preset_id, name)).await
            }
            Command::PresetDelete(request) => {
                let presets = store.presets();
                self.change(acked(presets.delete(request.preset_id))).await
            }
            Command::PresetApply(request) => {
                closed(&request.profile_ids)?;
                self.change(profiles.apply_preset(request)).await
            }
            Command::FingerprintRead(request) => answer(profiles.read_fingerprint(request)).await,
            Command::FingerprintCheck(request) => {
                let begun = self.inner.sessions.check_fingerprint(request.profile_id);
                answer(begun).await
            }
            Command::FingerprintRegenerate(request) => {
                closed(&request.profile_ids)?;
                self.change(profiles.regenerate(request.profile_ids)).await
            }
            Command::FingerprintRestore(request) => {
                closed(&[request.profile_id])?;
                self.change(profiles.restore_fingerprint(request)).await
            }
            Command::FingerprintUpdate(request) => {
                closed(&[request.profile_id])?;
                self.change(profiles.edit_fingerprint(request)).await
            }
            Command::RouteList(_) => {
                let (checks, places) = (&self.inner.checks, &self.inner.places);
                let programs = self.inner.tools.list().await;
                answer(routes.list(checks.running(), places.state(), programs)).await
            }
            Command::RouteCheck(request) => {
                self.inner.checks.begin(request.route_ids);
                done(&Ack {})
            }
            Command::PlacesBring(_) => {
                self.inner.checks.bring_places();
                done(&Ack {})
            }
            Command::SitesCheck(request) => answer(self.inner.network.visit(request.sites)).await,
            Command::RouteGet(request) => answer(store.routes().get(request.route_id)).await,
            Command::RouteLink(request) => answer(routes.link(request)).await,
            Command::RouteCreate(request) => {
                let created = self.change_routes(routes.create(request, caller)).await;
                self.bring_programs();
                created
            }
            Command::RouteImport(request) if request.dry_run => {
                answer(routes.import(request)).await
            }
            Command::RouteImport(request) => {
                let imported = async {
                    let done = routes.import(request).await?;
                    self.follow_routes(&done.renewed()).await?;
                    Ok::<_, CoreError>(done)
                };
                self.change_routes(imported).await
            }
            Command::RouteUpdate(request) => {
                let id = request.route_id;
                let leads_elsewhere = request.way.is_some() || request.password.is_some();
                let updated = async {
                    let card = routes.update(request, caller).await?;
                    if leads_elsewhere {
                        self.follow_routes(&[id]).await?;
                    }
                    Ok::<_, CoreError>(card)
                };
                self.change_routes(updated).await
            }
            Command::RouteDelete(request) => {
                let deleted = counted(routes.delete(request));
                let deleted = self.change_routes(deleted).await?;
                // Their profiles may go another way now.
                self.publish_profiles();
                Ok(deleted)
            }
            Command::RouteDistribute(request) => {
                let before = async {
                    if request.route_ids.is_empty() {
                        return Err(CoreError::Invalid {
                            field: "route_ids",
                            reason: "empty",
                        });
                    }
                    let rows = store.profiles();
                    let given = rows.assign_routes(request.profile_ids, request.route_ids);
                    Ok(ProfilesOutput {
                        profiles: given.await?,
                    })
                };
                self.change(before).await
            }
            Command::SubscriptionList(_) => answer(subscriptions.list()).await,
            Command::SubscriptionAdd(request) => {
                let added = self.change_routes(subscriptions.add(request)).await;
                self.bring_programs();
                added
            }
            Command::SubscriptionRefresh(request) => {
                subscriptions.refresh(request.subscription_ids);
                done(&Ack {})
            }
            Command::SubscriptionDelete(request) => {
                let deleted = subscriptions.delete(request.subscription_id);
                self.change_routes(acked(deleted)).await
            }
            Command::VaultReset(_) => self.change_routes(acked(routes.forget_passwords())).await,
            Command::VaultOpen(_) => self.change_routes(routes.ask_for_the_key()).await,
            Command::EngineList(_) => answer(engines.list()).await,
            Command::EngineInstall(EngineInstall { engine, version }) => {
                let begun = engines.packages.install(&engine, &version);
                answer(acked(async { begun.map_err(CoreError::from) })).await
            }
            Command::EnginePause(EnginePause { engine, version }) => {
                engines.packages.pause(&engine, &version);
                done(&Ack {})
            }
            Command::EngineCancel(EngineCancel { engine, version }) => {
                engines.packages.cancel(&engine, &version);
                done(&Ack {})
            }
            Command::EngineCheck(EngineCheck { engine, version }) => {
                let begun = engines.packages.check(&engine, &version);
                answer(acked(async { begun.map_err(CoreError::from) })).await
            }
            Command::EngineRemove(EngineRemove { engine, version }) => {
                answer(acked(engines.remove(engine, version))).await
            }
            Command::TrashEmpty(_) => self.change(profiles.empty_trash()).await,
            Command::GroupCreate(GroupCreate { name, color }) => {
                self.change(store.groups().create(name, color)).await
            }
            Command::GroupUpdate(request) => self.change(store.groups().update(request)).await,
            Command::GroupDelete(request) => {
                self.change(counted(store.groups().delete(request.group_id)))
                    .await
            }
            Command::StageCreate(StageCreate { name, color }) => {
                self.change(store.stages().create(name, color)).await
            }
            Command::StageUpdate(request) => self.change(store.stages().update(request)).await,
            Command::StageDelete(StageDelete {
                stage_id,
                move_to_stage_id,
            }) => {
                let stages = store.stages();
                self.change(counted(stages.delete(stage_id, move_to_stage_id)))
                    .await
            }
            Command::TagRename(TagRename { from, to }) => {
                let rows = store.profiles();
                self.change(counted(rows.replace_tag(from, Some(to)))).await
            }
            Command::TagDelete(request) => {
                let rows = store.profiles();
                self.change(counted(rows.replace_tag(request.tag, None)))
                    .await
            }
        }
    }

    /// Answers with the result of a change of profiles and tells everybody about it.
    async fn change<T, E>(
        &self,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<Reply, CommandError>
    where
        T: Serialize,
        E: HasErrorCode + Display,
    {
        let reply = answer(work).await?;
        self.publish_profiles();
        Ok(reply)
    }

    async fn change_routes<T, E>(
        &self,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<Reply, CommandError>
    where
        T: Serialize,
        E: HasErrorCode + Display,
    {
        let reply = answer(work).await?;
        self.publish(CoreEvent::RoutesChanged);
        Ok(reply)
    }

    /// These saved routes have other settings now. Whoever opens next goes by them, and the
    /// programs they need are brought.
    pub(crate) async fn follow_routes(&self, changed: &[RouteId]) -> Result<(), CoreError> {
        for route in self.inner.routes.affected(changed).await? {
            self.inner.network.renew(route);
        }
        self.bring_programs();
        Ok(())
    }

    /// Runs `work`, which touches the disk or the registry, on a blocking thread.
    pub(super) async fn with_env<T: Send + 'static>(
        &self,
        work: impl FnOnce(&AppEnv) -> T + Send + 'static,
    ) -> Result<T, CommandError> {
        let env = Arc::clone(&self.inner.env);
        tokio::task::spawn_blocking(move || work(&env))
            .await
            .map_err(|e| command_error(&CoreError::from(e)))
    }

    /// Starts something long and answers with its number at once. The events and
    /// `operation_get` tell how far it is.
    fn begin<T, W>(
        &self,
        name: CommandName,
        caller: &Caller,
        work: impl FnOnce(Hears) -> W,
    ) -> Reply
    where
        T: Serialize + Send + 'static,
        W: Future<Output = Result<T, CoreError>> + Send + 'static,
    {
        let registry = self.inner.registry.clone();
        let (op_id, stop) = registry.start(name.as_str(), caller);
        let far = registry.clone();
        let hears = move |done, total| {
            far.progress(moved(op_id, done, total));
            !stop.is_cancelled()
        };
        let work = tokio::spawn(work(Arc::new(hears)));
        tokio::spawn(async move {
            let ended = work.await;
            let outcome = match ended.map_err(CoreError::from).flatten() {
                Err(CoreError::Transfer(TransferProblem::Stopped)) => OperationOutcome::Cancelled,
                Ok(output) => match serde_json::to_value(output) {
                    Ok(value) => OperationOutcome::Succeeded(value),
                    Err(error) => OperationOutcome::Failed(command_error(&CoreError::from(error))),
                },
                Err(error) => OperationOutcome::Failed(command_error(&error)),
            };
            registry.finish(op_id, outcome);
        });
        Reply::Started(OperationRef {
            op_id,
            already_running: false,
        })
    }

    async fn system_status(&self) -> Result<Reply, CommandError> {
        done(&SystemStatusOutput {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            limits: self.inner.settings.view().await.file.limits,
        })
    }

    async fn system_snapshot(&self) -> Result<Reply, CommandError> {
        done(&SystemSnapshotOutput {
            operations: self.inner.registry.list(),
            settings_revision: self.inner.settings.view().await.revision,
        })
    }

    async fn settings_set(&self, request: SettingsGeneralSet) -> Result<Reply, CommandError> {
        let settings = &self.inner.settings;
        let before = settings.view().await;
        let saved = settings.set(request).await;
        // One half may have been saved before the other failed: whoever goes by it still has to
        // learn about the change that happened.
        let now = settings.view().await;
        let revision = now.revision;
        if now.db.network_past_filters != before.db.network_past_filters {
            self.inner.network.renew(RouteId::DIRECT);
        }
        if revision != before.revision {
            self.inner.way_out.follow().await;
            self.publish(CoreEvent::SettingsChanged { revision });
            self.inner.agents.follow(settings).await;
        }
        done(&saved.map_err(|e| command_error(&e))?)
    }
}
