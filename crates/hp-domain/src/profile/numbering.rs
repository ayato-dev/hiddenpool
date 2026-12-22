use std::collections::HashSet;

use super::ProfileName;
use crate::text::text_key;

/// `base 1`, `base 2` and so on without end. Names from `taken` are left out, so a second
/// batch continues the first one. A base that is too long for its number is cut.
pub fn numbered_names<'a>(
    base: &ProfileName,
    taken: impl IntoIterator<Item = &'a str>,
) -> impl Iterator<Item = ProfileName> {
    let taken: HashSet<String> = taken.into_iter().map(text_key).collect();
    let base = base.to_string();
    (1_usize..)
        .filter_map(move |number| {
            let number = number.to_string();
            let room = ProfileName::MAX_CHARS - number.len() - 1;
            let base: String = base.chars().take(room).collect();
            ProfileName::new(&format!("{} {number}", base.trim_end())).ok()
        })
        .filter(move |name| !taken.contains(&name.key()))
}
