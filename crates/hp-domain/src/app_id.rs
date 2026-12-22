//! The one place that names the project on GitHub and whose updates it trusts.

/// `<owner>/<repo>`; a placeholder until the owner decides. The address of updates derives
/// from it, and a test checks it against `repository` in the workspace manifest.
pub const GITHUB_REPO: &str = "OWNER/hiddenpool";

/// Whose signature a newer version must have: public keys of minisign, the present one and
/// perhaps the next one. Without any the program does not look for newer versions.
pub const UPDATE_KEYS: &[&str] = &[];
