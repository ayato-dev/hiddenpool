//! Xray and Tor for the tests of ways.

fn main() {
    if std::env::args().nth(1).as_deref() == Some("run") {
        hp_net::world::pretend_xray();
    } else {
        hp_net::world::pretend_tor();
    }
}
