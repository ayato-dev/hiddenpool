//! The login keychain. What is written stays on this computer and opens only for this person.
#![allow(
    deprecated,
    reason = "the newer keychain is only for programs with a paid signature of Apple"
)]

use std::ptr::{self, NonNull};

use hp_domain::Secret;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType,
};
use objc2_security::{
    SecACL, SecAccess, SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate, SecKeychain,
    SecKeychainPromptSelector, errSecDuplicateItem, errSecItemNotFound, errSecSuccess,
    kSecACLAuthorizationDecrypt, kSecAttrAccess, kSecAttrAccount, kSecAttrService, kSecClass,
    kSecClassGenericPassword, kSecMatchSearchList, kSecReturnData, kSecUseKeychain, kSecValueData,
};

use crate::PlatformError;

/// Shown as the account of the entry in Keychain Access.
const OWNER: &str = "HiddenPool";

type Query<'a> = Vec<(&'static CFString, &'a CFType)>;

/// `None`: the keychain of the person. Tests have one of their own.
struct Place(Option<CFRetained<SecKeychain>>);

const OF_THE_PERSON: Place = Place(None);

pub fn read(name: &str) -> Result<Option<Secret<Vec<u8>>>, PlatformError> {
    OF_THE_PERSON.read(name)
}

pub fn write(name: &str, secret: &Secret<Vec<u8>>) -> Result<(), PlatformError> {
    OF_THE_PERSON.write(name, secret)
}

pub fn remove(name: &str) -> Result<(), PlatformError> {
    OF_THE_PERSON.remove(name)
}

impl Place {
    fn read(&self, name: &str) -> Result<Option<Secret<Vec<u8>>>, PlatformError> {
        let mut found: *const CFType = ptr::null();
        let answer = self.about(name, |mut query| {
            // SAFETY: a constant of the system.
            query.push((unsafe { kSecReturnData }, CFBoolean::new(true)));
            // SAFETY: the query has the kinds of values its keys ask for; `found` is writable.
            unsafe { SecItemCopyMatching(dictionary(&query).as_opaque(), &raw mut found) }
        });
        if answer == errSecItemNotFound {
            return Ok(None);
        }
        done("SecItemCopyMatching", answer)?;
        let found = NonNull::new(found.cast_mut())
            // SAFETY: the call has handed over an object that is ours to release.
            .map(|found| unsafe { CFRetained::from_raw(found) })
            .and_then(|found| found.downcast::<CFData>().ok());
        Ok(found.map(|bytes| Secret::new(bytes.to_vec())))
    }

    fn write(&self, name: &str, secret: &Secret<Vec<u8>>) -> Result<(), PlatformError> {
        let bytes = CFData::from_bytes(secret.expose());
        // SAFETY: a constant of the system.
        let value: (&CFString, &CFType) = (unsafe { kSecValueData }, &bytes);
        let access = open_to_every_program()?;
        let added = {
            let service = CFString::from_str(name);
            let account = CFString::from_static_str(OWNER);
            let mut entry = entry(&service);
            // SAFETY: constants of the system.
            entry.extend(unsafe {
                [
                    (kSecAttrAccount, AsRef::<CFType>::as_ref(&*account)),
                    (kSecAttrAccess, access.as_ref()),
                    value,
                ]
            });
            if let Some(keychain) = &self.0 {
                // SAFETY: a constant of the system.
                entry.push((unsafe { kSecUseKeychain }, keychain.as_ref()));
            }
            // SAFETY: the entry has the kinds of values its keys ask for; no answer is wanted.
            unsafe { SecItemAdd(dictionary(&entry).as_opaque(), ptr::null_mut()) }
        };
        if added != errSecDuplicateItem {
            return done("SecItemAdd", added);
        }
        let changed = self.about(name, |query| {
            // SAFETY: both have the kinds of values their keys ask for.
            unsafe {
                SecItemUpdate(
                    dictionary(&query).as_opaque(),
                    dictionary(&[value]).as_opaque(),
                )
            }
        });
        done("SecItemUpdate", changed)
    }

    fn remove(&self, name: &str) -> Result<(), PlatformError> {
        // SAFETY: the query has the kinds of values its keys ask for.
        let removed = self.about(name, |query| unsafe {
            SecItemDelete(dictionary(&query).as_opaque())
        });
        if removed == errSecItemNotFound {
            return Ok(());
        }
        done("SecItemDelete", removed)
    }

    /// Hands over what finds the entry with this name.
    fn about<T>(&self, name: &str, act: impl FnOnce(Query<'_>) -> T) -> T {
        let service = CFString::from_str(name);
        let mut query = entry(&service);
        let list = self
            .0
            .as_ref()
            .map(|keychain| CFArray::from_retained_objects(std::slice::from_ref(keychain)));
        if let Some(list) = &list {
            // SAFETY: a constant of the system.
            query.push((unsafe { kSecMatchSearchList }, list.as_ref()));
        }
        act(query)
    }
}

fn entry(service: &CFString) -> Query<'_> {
    // SAFETY: constants of the system.
    unsafe {
        vec![
            (kSecClass, kSecClassGenericPassword.as_ref()),
            (kSecAttrService, service.as_ref()),
        ]
    }
}

fn dictionary(entries: &[(&CFString, &CFType)]) -> CFRetained<CFDictionary<CFString, CFType>> {
    let (keys, values): (Vec<&CFString>, Vec<&CFType>) = entries.iter().copied().unzip();
    CFDictionary::from_slices(&keys, &values)
}

/// The system binds an entry to the very file of the program that has made it. A newer version
/// of ours is another file, and the person would be asked for a password after every update. So
/// any program of this person may read the entry, as it is on Windows.
fn open_to_every_program() -> Result<CFRetained<SecAccess>, PlatformError> {
    let name = CFString::from_static_str(OWNER);
    let mut access = ptr::null_mut();
    // SAFETY: the place for the answer is writable.
    let made = unsafe { SecAccess::create(&name, None, NonNull::from(&mut access)) };
    done("SecAccessCreate", made)?;
    let access = NonNull::new(access).ok_or_else(|| failed("SecAccessCreate", "no answer"))?;
    // SAFETY: the call has handed over an object that is ours to release.
    let access = unsafe { CFRetained::from_raw(access) };
    // SAFETY: a constant of the system.
    let rules = unsafe { access.matching_acl_list(kSecACLAuthorizationDecrypt) };
    let rules = rules.ok_or_else(|| failed("SecAccessCopyMatchingACLList", "no answer"))?;
    // SAFETY: the answer is documented as a list of these.
    let rules: CFRetained<CFArray<SecACL>> = unsafe { CFRetained::cast_unchecked(rules) };
    for rule in rules.iter() {
        // SAFETY: without a list of programs every program is meant.
        let changed = unsafe { rule.set_contents(None, &name, SecKeychainPromptSelector(0)) };
        done("SecACLSetContents", changed)?;
    }
    Ok(access)
}

fn done(call: &'static str, answer: i32) -> Result<(), PlatformError> {
    if answer == errSecSuccess {
        return Ok(());
    }
    Err(failed(call, &format!("error {answer}")))
}

fn failed(call: &'static str, message: &str) -> PlatformError {
    PlatformError::Os {
        call,
        message: message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;

    /// A keychain in a file of its own: that of the person stays untouched, and nobody is
    /// asked for anything.
    fn own_place(folder: &tempfile::TempDir) -> Place {
        const PASSWORD: &str = "test";
        let path = folder.path().join("test.keychain");
        let path = CString::new(path.to_str().unwrap()).unwrap();
        let mut keychain = ptr::null_mut();
        // SAFETY: the path ends with a zero, the password comes with its length, and the place
        // for the answer is writable.
        let made = unsafe {
            assert_eq!(SecKeychain::set_user_interaction_allowed(false), 0);
            SecKeychain::create(
                NonNull::new(path.as_ptr().cast_mut()).unwrap(),
                u32::try_from(PASSWORD.len()).unwrap(),
                PASSWORD.as_ptr().cast(),
                false,
                None,
                NonNull::from(&mut keychain),
            )
        };
        assert_eq!(made, errSecSuccess);
        // SAFETY: the call has handed over an object that is ours to release.
        Place(Some(unsafe {
            CFRetained::from_raw(NonNull::new(keychain).unwrap())
        }))
    }

    #[test]
    fn a_secret_is_kept_replaced_and_removed() {
        let folder = tempfile::tempdir().unwrap();
        let place = own_place(&folder);
        let name = "HiddenPool test";
        assert!(place.read(name).unwrap().is_none());
        for bytes in [vec![7_u8; 32], vec![0, 1, 2]] {
            place.write(name, &Secret::new(bytes.clone())).unwrap();
            assert_eq!(*place.read(name).unwrap().unwrap().expose(), bytes);
        }
        assert!(place.read("HiddenPool test 2").unwrap().is_none());
        place.remove(name).unwrap();
        assert!(place.read(name).unwrap().is_none());
        place.remove(name).unwrap();
    }
}
