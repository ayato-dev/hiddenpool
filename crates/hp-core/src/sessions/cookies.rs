//! Cookies of a profile (06 §8). A browser with a channel is asked for them; a closed profile
//! opens aside for a moment.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use hp_automation::{DriveError, Driver, Jar};
use hp_domain::ProfileId;
use hp_domain::command::Caller;
use hp_domain::command::cookies::{
    CookieAbout, CookieClear, CookieClearOutput, CookieExport, CookieExportOutput, CookieImport,
    CookieImportOutput, CookieList,
};
use hp_domain::cookie::{Cookie, Partition, ReadCookies, parse_cookies, write_cookies};
use hp_domain::extension::Family;
use hp_domain::profile::ProfileKind;
use hp_domain::session::{LaunchProblem, SessionState};
use hp_engines::bring_tabs_back;
use tokio::fs::File;
use tokio::io::AsyncReadExt as _;
use tokio::sync::oneshot;

use super::held::{Held, Place};
use super::{Purpose, SessionsService, Wishes};
use crate::error::CoreError;
use crate::pages::PagesError;

const DAY: i64 = 24 * 60 * 60;
/// Without this a cookie that ends with the browser would end with the one we open aside.
const LASTS_FOR: i64 = 30 * DAY;
/// Browsers keep a cookie for 400 days, and Firefox drops one that wants more.
const LONGEST: i64 = 399 * DAY;
const LARGEST_FILE: u64 = 16 << 20;

/// What to do with the cookies of a browser.
#[derive(Debug, Clone)]
pub(crate) enum CookieWork {
    Read,
    Put {
        cookies: Vec<Cookie>,
        replace: bool,
    },
    /// Of these sites; of all when there are none.
    Clear(Vec<String>),
}

/// What has come of it.
#[derive(Debug, Default)]
pub(crate) struct CookiesDone {
    /// All that were there.
    pub cookies: Vec<Cookie>,
    pub refused: usize,
    pub removed: usize,
}

impl CookieWork {
    pub fn is_read(&self) -> bool {
        matches!(self, Self::Read)
    }

    /// Goes on to its end even when nobody waits for it any more: in the middle of a change the old
    /// cookies are gone and the new ones are not there yet.
    pub async fn run(&self, driver: &Driver) -> Result<CookiesDone, DriveError> {
        let (work, jar) = (self.clone(), driver.jar());
        let done = tokio::spawn(async move { work.run_in(&jar).await });
        done.await.unwrap_or_else(|error| {
            tracing::error!(%error, "work with cookies fell over");
            Err(DriveError::Gone)
        })
    }

    async fn run_in(&self, jar: &Jar) -> Result<CookiesDone, DriveError> {
        Ok(match self {
            Self::Read => CookiesDone {
                cookies: jar.cookies().await?,
                ..CookiesDone::default()
            },
            Self::Put { cookies, replace } => {
                let sites: BTreeSet<String> = cookies
                    .iter()
                    .filter(|_| *replace)
                    .map(|cookie| cookie.site().to_owned())
                    .collect();
                let mut removed = 0;
                if !sites.is_empty() {
                    let sites: Vec<String> = sites.into_iter().collect();
                    removed = clear(jar, &sites).await?;
                }
                jar.put(cookies).await?;
                CookiesDone {
                    refused: count_missing(jar, cookies).await?,
                    removed,
                    ..CookiesDone::default()
                }
            }
            Self::Clear(sites) => CookiesDone {
                removed: clear(jar, sites).await?,
                ..CookiesDone::default()
            },
        })
    }
}

/// What makes two cookies the same one.
fn mark(cookie: &Cookie) -> (&str, &str, &str, Option<&Partition>) {
    let partition = cookie.partition.as_ref();
    (&cookie.name, &cookie.path, cookie.site(), partition)
}

/// How many of these the browser does not have: it drops some without a word.
async fn count_missing(jar: &Jar, cookies: &[Cookie]) -> Result<usize, DriveError> {
    let there = jar.cookies().await?;
    let there: HashSet<_> = there.iter().map(mark).collect();
    let is_missing = |cookie: &&Cookie| !there.contains(&mark(cookie));
    Ok(cookies.iter().filter(is_missing).count())
}

/// Removes the cookies of these sites, or all when there are none, and tells how many are gone.
async fn clear(jar: &Jar, sites: &[String]) -> Result<usize, DriveError> {
    let mut old = jar.cookies().await?;
    old.retain(|cookie| cookie.is_of(sites));
    if sites.is_empty() {
        jar.clear().await?;
    } else {
        // No browser has a word for removing some of them. One that has ended long ago takes the
        // place of the same one and is gone at once.
        for cookie in &mut old {
            cookie.expires = Some(1);
        }
        jar.put(&old).await?;
    }
    count_missing(jar, &old).await
}

/// Reads no more than [`LARGEST_FILE`], whatever lies there.
async fn read_file(path: &str) -> Result<String, CoreError> {
    let mut read = Vec::new();
    let done = async {
        let file = File::open(path).await?;
        file.take(LARGEST_FILE + 1).read_to_end(&mut read).await
    };
    match done.await {
        Ok(size) if size as u64 <= LARGEST_FILE => Ok(String::from_utf8_lossy(&read).into_owned()),
        _ => Err(invalid("cookies_unreadable")),
    }
}

/// A name without its folder would count from wherever this program was started, and whoever has
/// sent it is somewhere else.
fn with_its_folder(path: String) -> Result<String, CoreError> {
    if Path::new(&path).is_absolute() {
        return Ok(path);
    }
    Err(CoreError::Invalid {
        field: "path",
        reason: "path_not_absolute",
    })
}

fn invalid(reason: &'static str) -> CoreError {
    CoreError::Invalid {
        field: "cookies",
        reason,
    }
}

impl SessionsService {
    async fn with_cookies(
        &self,
        id: ProfileId,
        caller: &Caller,
        mut work: CookieWork,
    ) -> Result<CookiesDone, CoreError> {
        let now = self.inner.parts.clock.now_ms() / 1000;
        if let CookieWork::Put { cookies, .. } = &mut work {
            for expires in cookies
                .iter_mut()
                .filter_map(|cookie| cookie.expires.as_mut())
            {
                *expires = (*expires).min(now + LONGEST);
            }
        }
        match self.pages(id, caller) {
            Ok(task) => return Ok(task.cookies(work).await?),
            Err(PagesError::NotOpen) => {}
            Err(problem) => return Err(problem.into()),
        }
        // Held first: what is true of the card now has to be true when the browser starts.
        let held = self.hold_all(&[id], &SessionState::Starting)?;
        self.make_sure_not_ending()?;
        let card = self.usable(id).await?;
        if card.kind == ProfileKind::Disposable {
            return Err(invalid("cookies_disposable"));
        }
        if let CookieWork::Put { cookies, .. } = &mut work {
            for cookie in cookies {
                cookie.expires.get_or_insert(now + LASTS_FOR);
            }
        }
        self.open_aside(id, held, work).await
    }

    /// Opens the browser of a held profile with its own data. Nobody sees its window, and it
    /// visits no site.
    async fn open_aside(
        &self,
        id: ProfileId,
        mut held: Held,
        work: CookieWork,
    ) -> Result<CookiesDone, CoreError> {
        let Some(Place { close, .. }) = held.pass(id) else {
            return Err(CoreError::ProfileRunning(id));
        };
        let wishes = Wishes {
            close,
            purpose: Purpose::Cookies,
            ..Wishes::default()
        };
        self.tell();
        let (told, hears) = oneshot::channel();
        self.see_to_the_end(id, move |this| async move {
            let done = this.work_aside(id, &wishes, work).await;
            let ended = done.as_ref().map(|_| ()).map_err(Clone::clone);
            // Whoever has asked may not wait any more.
            let _ = told.send(done);
            ended
        });
        let done = hears.await.unwrap_or(Err(LaunchProblem::Internal));
        // Whoever goes on at once must not find the profile busy.
        self.wait_while(&[id], SessionState::is_active).await;
        done.map_err(|problem| {
            tracing::warn!(profile = %id, problem = problem.name(), "nobody gets to the cookies");
            invalid("cookies_not_opened")
        })
    }

    async fn work_aside(
        &self,
        id: ProfileId,
        wishes: &Wishes,
        work: CookieWork,
    ) -> Result<CookiesDone, LaunchProblem> {
        let parts = &self.inner.parts;
        let ready = wishes.unless_closed(self.get_ready(id, wishes)).await?;
        let entrance = wishes.unless_closed(parts.entrance(&ready)).await?;
        parts.seals.touched(id);
        let work = async move |driver: Driver| {
            let done = work.run(&driver).await;
            // It writes everything down before it ends, and may be gone before it answers.
            let _ = driver.close().await;
            done
        };
        let (folder, family) = (parts.folders.path(id), Family::of(&ready.card.engine));
        let done = self.unseen(ready, entrance, folder.clone(), &wishes.close, work);
        let done = done.await;
        let back = tokio::task::spawn_blocking(move || bring_tabs_back(&folder, family));
        if let Err(error) = back.await.map_err(std::io::Error::from).flatten() {
            tracing::warn!(profile = %id, %error, "the tabs come back only with the next start");
        }
        done
    }

    pub async fn cookie_list(
        &self,
        request: CookieList,
        caller: &Caller,
    ) -> Result<Vec<CookieAbout>, CoreError> {
        let done = self.with_cookies(request.profile_id, caller, CookieWork::Read);
        let mut cookies = done.await?.cookies;
        cookies.retain(|cookie| cookie.is_of(&request.sites));
        let about = |cookie: Cookie| CookieAbout {
            name: cookie.name,
            domain: cookie.domain,
            path: cookie.path,
            expires: cookie.expires,
            http_only: cookie.http_only,
            secure: cookie.secure,
            same_site: cookie.same_site,
        };
        Ok(cookies.into_iter().map(about).collect())
    }

    pub async fn cookie_import(
        &self,
        request: CookieImport,
        caller: &Caller,
    ) -> Result<CookieImportOutput, CoreError> {
        let text = match (request.text, request.path) {
            (Some(text), _) => text,
            (None, Some(path)) => read_file(&with_its_folder(path)?).await?,
            (None, None) => String::new(),
        };
        let ReadCookies { cookies, skipped } = parse_cookies(&text);
        if cookies.is_empty() {
            return Err(invalid("cookies_none"));
        }
        let count = cookies.len();
        let put = CookieWork::Put {
            cookies,
            replace: request.replace,
        };
        let done = self.with_cookies(request.profile_id, caller, put).await?;
        Ok(CookieImportOutput {
            count: count - done.refused,
            skipped: skipped + done.refused,
        })
    }

    pub async fn cookie_export(
        &self,
        request: CookieExport,
        caller: &Caller,
    ) -> Result<CookieExportOutput, CoreError> {
        // It could write over any file of the person.
        if request.path.is_some() && matches!(caller, Caller::Mcp { .. }) {
            return Err(CoreError::Invalid {
                field: "path",
                reason: "only_the_person",
            });
        }
        let path = request.path.map(with_its_folder).transpose()?;
        let done = self.with_cookies(request.profile_id, caller, CookieWork::Read);
        let mut cookies = done.await?.cookies;
        let is_wanted =
            |cookie: &Cookie| cookie.is_of(&request.sites) && request.format.can_tell(cookie);
        cookies.retain(is_wanted);
        let count = cookies.len();
        let text = write_cookies(&cookies, request.format);
        let Some(path) = path else {
            return Ok(CookieExportOutput {
                count,
                text: Some(text),
            });
        };
        if count == 0 {
            // An empty file would only look like a success.
            return Err(invalid("cookies_nothing"));
        }
        let written = tokio::fs::write(&path, text).await;
        written.map_err(|error| {
            tracing::info!(%error, "cookies cannot be written there");
            invalid("cookies_unwritable")
        })?;
        Ok(CookieExportOutput { count, text: None })
    }

    pub async fn cookie_clear(
        &self,
        request: CookieClear,
        caller: &Caller,
    ) -> Result<CookieClearOutput, CoreError> {
        let clear = CookieWork::Clear(request.sites);
        let done = self.with_cookies(request.profile_id, caller, clear).await?;
        Ok(CookieClearOutput {
            count: done.removed,
        })
    }
}
