# smoltcp 0.14.0 with two repairs

The source of the crate as it is on crates.io (0BSD, `LICENSE-0BSD.txt`), without its tests,
examples and benchmarks. Everything changed is marked with `HiddenPool:` in `src/socket/tcp.rs`:

1. A segment that fits into the receive buffer is taken even past the edge of the advertised
   window. Without it two sides that send a lot at once may wait for each other for ever, and a
   site can stop the whole stack with a crafted segment
   (<https://github.com/smoltcp-rs/smoltcp/issues/1266>, the third part).
2. The timer of the zero window probe stops when there is nothing left to send. Without it
   `Interface::poll` may never return (the same issue, the second part).

Take the crate from crates.io again as soon as a release has both.
