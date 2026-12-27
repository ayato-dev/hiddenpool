use std::collections::HashSet;

use super::ProfileName;
use crate::text::text_key;

/// `base 1`, `base 2` and so on without end. Names from `taken` are left out, so a second
/// batch continues the first one.
pub fn numbered_names<'a>(
    base: &ProfileName,
    taken: impl IntoIterator<Item = &'a str>,
) -> impl Iterator<Item = ProfileName> {
    let taken: HashSet<String> = taken.into_iter().map(text_key).collect();
    let base = base.clone();
    (1..)
        .map(move |number| base.numbered(number))
        .filter(move |name| !taken.contains(&name.key()))
}
