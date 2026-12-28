//! Made-up proxies in every state there is, for pictures.

use std::rc::Rc;

use gpui_kit::Context;
use hp_domain::SubscriptionId;
use hp_domain::geo::GeoBaseState;
use hp_domain::route::{CheckReport, RouteCard};
use hp_domain::subscription::SubscriptionCard;

use super::{Changed, ProxiesStore};

impl ProxiesStore {
    /// As it is on the first day, for pictures.
    pub fn pretend_nothing(&mut self, cx: &mut Context<Self>) {
        self.cards = Rc::default();
        cx.emit(Changed);
        cx.notify();
    }

    /// Shows VPN servers instead of the proxies, for pictures.
    pub fn pretend_servers(&mut self, cx: &mut Context<Self>) {
        let subscription = serde_json::json!({
            "id": SubscriptionId::new(), "name": "Быстрый VPN", "host": "sub.example.net",
            "refresh_hours": 24, "fetched_at": 1_797_930_000_000_i64, "routes": 24, "gone": 1,
            "problem": { "problem": "unsupported", "count": 5 },
            "usage": { "used": 6_630_043_024_u64, "total": 107_374_182_400_u64,
                       "ends_at": 1_798_675_200_000_i64 }
        });
        let broken = serde_json::json!({
            "id": SubscriptionId::new(), "name": "Запасной", "host": "b.example", "routes": 3,
            "gone": 0, "refresh_hours": 24, "problem": { "problem": "refused", "status": 403 }
        });
        let known = [subscription, broken].map(serde_json::from_value::<SubscriptionCard>);
        self.subscriptions = known.into_iter().filter_map(Result::ok).collect();
        let mut cards = servers();
        for (card, report) in cards.iter_mut().zip(sample()).skip(1) {
            card.subscription = self.subscriptions.first().map(|known| known.id);
            card.last_check = report;
        }
        self.cards = Rc::new(cards.into());
        self.checking.clear();
        let xray = serde_json::json!({
            "engine": "xray", "name": "Xray", "based_on": "", "version": "1",
            "browser_version": "", "recommended": true, "source_url": "", "license": "",
            "download_size": 100, "installed_size": 100, "profiles": 0, "state": "downloading",
            "done": 40
        });
        self.programs = serde_json::from_value(xray).into_iter().collect();
        cx.emit(Changed);
        cx.notify();
    }

    /// Shows every state of a proxy there is, for pictures.
    pub fn pretend(&mut self, cx: &mut Context<Self>) {
        let mut cards = self.cards.to_vec();
        for (card, report) in cards.iter_mut().zip(sample()) {
            card.last_check = report.map(|report| CheckReport {
                checked_at: card.created_at,
                ..report
            });
        }
        self.cards = Rc::new(cards.into());
        self.checking = self
            .cards
            .iter()
            .skip(2)
            .take(1)
            .map(|card| card.id)
            .collect();
        self.places = GeoBaseState::Ready {
            month: "2026-12".to_owned(),
        };
        cx.emit(Changed);
        cx.notify();
    }
}

/// VPN servers of every kind with a subscription, for pictures.
fn servers() -> Vec<RouteCard> {
    use hp_domain::route::{Line, Listed, Protocol, Way, parse_line};

    let link = |link: &str| match parse_line(link, &Protocol::Unknown) {
        Line::Other(Listed { way, .. }) => Some(way),
        _ => None,
    };
    let id = "0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
    let key = "jNXHt1yRo0vDuchQlIP6Z0ZvjT3KtzVI-T4E7RoLJS0";
    let ways = [
        (
            "Амстердам",
            link(&format!(
                "vless://{id}@198.51.100.20:443?security=reality&sni=www.example.com&pbk={key}"
            )),
        ),
        (
            "Варшава",
            link("hy2://a@pl.example.net:443?sni=cdn.example.net"),
        ),
        ("Рига", link("trojan://a@lv.example.net:443")),
        (
            "Tor",
            serde_json::from_str::<Way>(r#"{"kind":"tor","country":"DE","bridges":"own"}"#).ok(),
        ),
    ];
    // The same ones every time: the window remembers what it is about.
    let id = |number: usize| {
        format!("00000000-0000-4000-8000-00000000000{number}")
            .parse()
            .ok()
    };
    let card = |(number, (name, way)): (usize, (&str, Option<Way>))| {
        Some(RouteCard {
            id: id(number)?,
            name: hp_domain::profile::RouteName::new(name).ok()?,
            way: way?,
            password: hp_domain::route::PasswordState::Set,
            created_at: 0,
            updated_at: 0,
            subscription: None,
            is_gone: name == "Рига",
            ignores_new_address: false,
            profiles: 2,
            last_check: None,
        })
    };
    ways.into_iter().enumerate().filter_map(card).collect()
}

/// What the last checks of the proxies may have found.
fn sample() -> Vec<Option<CheckReport>> {
    let works = |country: &str, city: &str, zone: &str, latency: u32| {
        serde_json::json!({ "checked_at": 0, "exit": "known", "ip": "198.51.100.20",
            "latency_ms": latency, "datagrams": "yes", "place": { "country": country,
            "city": city, "time_zone": zone, "network": "Example Networks" } })
    };
    let fails = |problem: &str| {
        serde_json::json!({ "checked_at": 0, "exit": "unknown", "answers": 0, "datagrams": "no",
            "problem": { "hop": 0, "problem": problem } })
    };
    let reports = [
        serde_json::Value::Null,
        works("DE", "Berlin", "Europe/Berlin", 84),
        works("DE", "Berlin", "Europe/Berlin", 91),
        works("PL", "Warsaw", "Europe/Warsaw", 120),
        works("GB", "London", "Europe/London", 66),
        works("US", "New York", "America/New_York", 210),
        fails("rejected"),
        fails("server_silent"),
        works("PL", "Warsaw", "Europe/Warsaw", 230),
    ];
    let read = |report| match serde_json::from_value(report) {
        Ok(report) => report,
        Err(error) => {
            tracing::error!(%error, "a sample is broken");
            None
        }
    };
    reports.into_iter().map(read).collect()
}
