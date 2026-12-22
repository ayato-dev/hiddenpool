//! The list of languages a browser tells to sites (04 §8.2).

use hp_domain::identity::IdentitySeed;

use crate::Draw;

/// What a browser set up in `main` has in its list. `main` is a tag such as `de-DE`; a script
/// inside it is dropped, as browsers do.
#[must_use]
pub fn languages(main: &str, seed: &IdentitySeed) -> Vec<String> {
    let mut parts = main.split('-');
    let language = parts.next().unwrap_or_default().to_ascii_lowercase();
    let region = parts.find(|part| part.len() == 2 || part.bytes().all(|b| b.is_ascii_digit()));
    let mut list = Vec::new();
    if let Some(region) = region {
        list.push(format!("{language}-{}", region.to_ascii_uppercase()));
    }
    // Two people of three also have English there.
    let with_english = language != "en" && Draw::new(seed, "locale").below(3) < 2;
    list.push(language);
    if with_english {
        list.extend(["en-US".to_owned(), "en".to_owned()]);
    }
    list
}
