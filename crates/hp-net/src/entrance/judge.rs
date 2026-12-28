//! Names behind a proxy of this computer or of its home network (03 §3.6). It looks them up here,
//! where they may lead to a program beside it or to the router, and nobody would judge the
//! address. So the public services are asked about a name first, through the same proxy.
//!
//! Only pages are judged. What we ask ourselves is chosen by us, and the tripwire cannot wait for
//! anybody else.

use hp_domain::host::Host;

use crate::Route;
use crate::names::{Names, Silence};
use crate::policy::{self, Closed};

/// What the rest of the world knows of names. `None`: they are looked up where it does no harm, or
/// where the address is judged. Which ones a profile has asked about the others do not find out.
#[derive(Debug)]
pub struct Judge(Option<Names>);

impl Judge {
    pub fn of(route: &Route) -> Self {
        let is_needed = route.looks_names_up_here();
        Self(is_needed.then(|| Names::new(Vec::new())))
    }

    /// Whether a page may go to `host` by this `route`, as far as its name goes.
    pub async fn lets(&self, route: &Route, host: &Host) -> Result<(), Closed> {
        let (Some(names), Host::Name(name)) = (&self.0, host) else {
            return Ok(());
        };
        match names.ask(route, name, true).await {
            Ok(found) if !found.is_empty() => policy::judge_all(found),
            Ok(_) | Err(Silence::OfOne) => Err(Closed::Refused),
            // Otherwise no page at all would open here.
            Err(Silence::OfAll) => Ok(()),
        }
    }
}

#[cfg(all(test, feature = "test-support"))]
#[allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::net::UdpSocket;
    use tokio::time::timeout;

    use super::*;
    use crate::entrance::{Entrance, Opening};
    use crate::names::tests::{HOME, NOBODY, service};
    use crate::tls::Trust;
    use crate::world::{
        Kind, NAME_SERVICES, Outside, SITE, Spy, ask, browse, hop, limits, named_hop, proxy,
        through,
    };

    /// The entrance to a proxy of this computer, which knows every name.
    async fn entrance(outside: &Outside) -> Entrance {
        for name in [HOME, NOBODY] {
            outside.names(name, outside.address_of(SITE));
        }
        let server = proxy(outside, Kind::Socks5, "", "").await;
        let route = through(&Spy::default(), vec![hop(Kind::Socks5, server, "", "")]);
        let service = SocketAddr::new(NAME_SERVICES[0].parse().unwrap(), 443);
        let names = Names::of(vec![("dns.test".to_owned(), service)], Trust::Anything);
        let listener = hp_platform::net::listen_on_loopback(0).unwrap();
        let opening = Opening {
            datagrams: true,
            ..Opening::default()
        };
        let (judge, probes) = (Judge(Some(names)), Outside::unwatched());
        Entrance::judged(listener, route, judge, opening, &probes, limits()).unwrap()
    }

    #[tokio::test]
    async fn a_name_that_leads_home_is_closed_behind_a_proxy_of_this_computer() {
        let outside = Outside::with_a_site().await;
        let (service, _works) = service().await;
        outside.names(NAME_SERVICES[0], service);
        let entrance = entrance(&outside).await;
        assert!(browse(&entrance, SITE, 443).await.is_ok());
        assert_eq!(browse(&entrance, NOBODY, 443).await.unwrap_err(), 2);
        // It looks like the router of anybody else, which does not answer.
        let home = browse(&entrance, HOME, 443);
        let answer = timeout(Duration::from_millis(500), home).await;
        assert!(answer.is_err(), "{answer:?}");
        assert_eq!(outside.asked(), [SITE]);

        let association = [5, 3, 0, 1, 0, 0, 0, 0, 0, 0];
        let (_control, port) = ask(entrance.port(), &association).await.unwrap();
        let radio = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        radio.connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        for name in [HOME, NOBODY, SITE] {
            let length = u8::try_from(name.len()).unwrap();
            let packet = [&[0, 0, 0, 3, length], name.as_bytes(), &[0, 80], b"hello"].concat();
            radio.send(&packet).await.unwrap();
        }
        let mut packet = [0; 64];
        let heard = timeout(Duration::from_secs(5), radio.recv(&mut packet)).await;
        assert_eq!(&packet[10..heard.unwrap().unwrap()], b"hello");
        assert_eq!(outside.asked(), [SITE]);
    }

    /// Otherwise no page would open where the public services are closed.
    #[tokio::test]
    async fn where_nobody_tells_names_the_proxy_is_believed() {
        let outside = Outside::with_a_site().await;
        let entrance = entrance(&outside).await;
        assert!(browse(&entrance, HOME, 443).await.is_ok());
    }

    #[test]
    fn only_the_names_a_proxy_of_this_computer_looks_up_are_judged() {
        let is_needed = |hosts: &[&str]| {
            let hop = |host: &&str| named_hop(Kind::Socks5, host, 1080, "", "");
            let route: Arc<Route> = through(&Spy::default(), hosts.iter().map(hop).collect());
            Judge::of(&route).0.is_some()
        };
        assert!(is_needed(&["127.0.0.1"]));
        assert!(is_needed(&["192.168.1.1", "localhost"]));
        assert!(!is_needed(&["proxy.example.com"]));
        // The last one looks the names up, and it is somewhere else.
        assert!(!is_needed(&["127.0.0.1", "proxy.example.com"]));
        assert!(!is_needed(&["proxy.example.com", "127.0.0.1"]));
    }
}
