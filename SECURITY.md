# Security

Please report a weakness privately: **Security, Report a vulnerability** on the page of the
repository. Do not open an issue for it. Somebody answers as soon as they can.

What counts most:

- a browser goes online around the way of its profile, or tells the real address;
- data of a profile with a password can be read without it;
- an agent does something it had to ask about, or gets a password;
- a site, a file with profiles, an extension or a list of proxies runs code or reaches files;
- an update without our signature is installed.

What HiddenPool does not promise: a program that already runs under your account of Windows can read
whatever you can read, and that includes profiles while they are open.

## Is the file ours

Every release has `SHA256SUMS.txt`, and [README.md](README.md) tells how to compare a file with it.

There is no signature yet, and the program does not update itself. Once it does, `SHA256SUMS.txt` has
a signature of [minisign](https://jedisct1.github.io/minisign/) beside it, the program checks the same
signature before an update, and the public key is `UPDATE_KEYS` in
[app_id.rs](crates/hp-domain/src/app_id.rs).

```powershell
minisign -V -P <the key> -m SHA256SUMS.txt
```
