//! Ready extensions (05 §5.7): the list comes with the program, the packages from their authors or
//! from a store.

use hp_domain::catalogue::ReadyExtension;
use hp_domain::command::Caller;
use hp_domain::command::extensions::{
    ExtensionCatalogueAdd, ExtensionCatalogueAdded, RefusedBuild,
};
use hp_domain::extension::{ExtensionCard, Family, Origin, PackageProblem};
use hp_engines::load;
use hp_extensions::catalogue::{Entry, Package, Source};
use hp_extensions::{Asked, Files};
use hp_store::Stored;

use super::{ExtensionsService, LARGEST, to_package};
use crate::error::{CoreError, command_error};
use crate::updates::is_hash;

/// What the library has of an entry for this family. One that has come as a file may be anything
/// under the name of another.
fn known<'a>(library: &'a [Stored], family: Family, source: &Source) -> Option<&'a Stored> {
    library.iter().find(|known| {
        let (told, origin) = (&known.card.description, &known.card.origin);
        let is_it = match source {
            Source::Package(package) => {
                told.browser_id == package.browser_id
                    || package.store_id.as_ref() == Some(&told.browser_id)
            }
            Source::Store(name) => match origin {
                Origin::Mozilla { slug } => slug == name,
                _ => told.browser_id == *name,
            },
        };
        told.family == family && *origin != Origin::File && is_it
    })
}

impl ExtensionsService {
    /// All there are, and which of them the library has.
    pub async fn catalogue(&self) -> Result<Vec<ReadyExtension>, CoreError> {
        let library = self.inner.store.extensions().list().await?;
        let id = |family, source: &Source| Some(known(&library, family, source)?.card.id);
        let entries = self.inner.sources.catalogue.entries().iter();
        Ok(entries.map(|entry| entry.shown(id)).collect())
    }

    /// Whatever goes wrong with one browser, the other gets its own.
    pub async fn add_ready(
        &self,
        wish: ExtensionCatalogueAdd,
        caller: &Caller,
    ) -> Result<ExtensionCatalogueAdded, CoreError> {
        let entry = self.inner.sources.catalogue.find(&wish.entry);
        let entry = entry.ok_or(PackageProblem::NotFound)?;
        let is_wanted = |family| wish.families.is_empty() || wish.families.contains(&family);
        let (mut added, mut refused) = (Vec::new(), Vec::new());
        for (family, source) in entry.sources().filter(|(family, _)| is_wanted(*family)) {
            // Downloads and packages make it too large for the future of every command.
            match Box::pin(self.add_build(entry, family, source, caller)).await {
                Ok(card) => added.push(card),
                Err(error) => refused.push((family, error)),
            }
        }
        if added.is_empty() {
            let first = refused.into_iter().next().map(|(_, error)| error);
            return Err(first.unwrap_or(PackageProblem::NotFound.into()));
        }
        let refused = refused.iter().map(|(family, error)| RefusedBuild {
            family: *family,
            error: command_error(error),
        });
        Ok(ExtensionCatalogueAdded {
            refused: refused.collect(),
            added,
        })
    }

    async fn add_build(
        &self,
        entry: &Entry,
        family: Family,
        source: &Source,
        caller: &Caller,
    ) -> Result<ExtensionCard, CoreError> {
        let _turn = self.inner.turn.lock().await;
        let library = self.inner.store.extensions().list().await?;
        if let Some(known) = known(&library, family, source) {
            return Ok(self.shown(known.clone()));
        }
        match source {
            Source::Store(name) => {
                let wanted = Source::in_store(name, family).ok_or(PackageProblem::Unclear)?;
                self.add_wanted(wanted, caller).await
            }
            Source::Package(package) => {
                let asked = Asked {
                    family: Some(family),
                    browser_id: Some(package.browser_id.clone()),
                    is_vouched_for: true,
                    key: package.key(),
                };
                let files = Files::Package(self.released(package).await?);
                let prepared = self.prepare(files, asked).await?;
                let entry = entry.id.clone();
                self.keep(prepared, Origin::Catalogue { entry }, caller)
                    .await
            }
        }
    }

    /// The very file the list knows. Where the address leads to does not matter then.
    pub(super) async fn released(&self, package: &Package) -> Result<Vec<u8>, PackageProblem> {
        let loaded = load(&*self.inner.way_out, &package.url, &self.agent(), LARGEST).await;
        let body = loaded.map_err(to_package)?.body;
        if body.len() as u64 != package.size || !is_hash(&package.sha256, &body) {
            return Err(PackageProblem::Signature);
        }
        Ok(body)
    }

    /// The ready extension the Chrome Web Store has under this identifier, if the library has it
    /// from its author. The two are one and the same, and nobody needs both.
    pub(super) async fn twin(&self, store_id: &str) -> Result<Option<ExtensionCard>, CoreError> {
        let library = self.inner.store.extensions().list().await?;
        let twin = library.into_iter().find(|known| {
            let told = &known.card.description;
            let Origin::Catalogue { entry } = &known.card.origin else {
                return false;
            };
            let package = self.inner.sources.catalogue.package(entry, told.family);
            package.is_some_and(|package| package.store_id.as_deref() == Some(store_id))
        });
        Ok(twin.map(|twin| self.shown(twin)))
    }
}
