# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately: open the **Security** tab of this repository and choose
**Report a vulnerability**. Don't open a public issue.

These matter most:

- a browser goes online without the proxy of its profile, or reveals the real IP address;
- the data of a password-protected profile can be read without the password;
- an agent does something it was supposed to ask about, or gets hold of a password;
- a website, a profile file, an extension or a proxy list runs code or reaches files on the computer;
- an update without a valid signature gets installed.

HiddenPool does not protect you from software that already runs under your own user account. Such a
program can read everything you can, including profiles while they are open.

## Verifying a release

Every release contains `SHA256SUMS.txt` and its signature, `SHA256SUMS.txt.minisig`, made with
[minisign](https://jedisct1.github.io/minisign/). To check the signature:

```sh
minisign -V -P RWQuJ9w7oPwNTZjlAvXqL5IXtH37Ik7WTrMoaRUd3HVdGl86CkAm1n92 -m SHA256SUMS.txt
```

The key is the one in `UPDATE_KEYS` in [app_id.rs](crates/hp-domain/src/app_id.rs). HiddenPool uses it to
verify updates before it installs them.
