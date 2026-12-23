use rusqlite_migration::{M, Migrations};

/// The schema version a database has after every migration below is applied.
pub const LATEST_SCHEMA: i64 = 9;

#[must_use]
pub fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("../migrations/0001_core_setting.sql")),
        M::up(include_str!("../migrations/0002_profiles.sql")),
        M::up(include_str!("../migrations/0003_network.sql")),
        M::up(include_str!("../migrations/0004_subscriptions.sql")),
        M::up(include_str!("../migrations/0005_selfcheck.sql")),
        M::up(include_str!("../migrations/0006_extensions.sql")),
        M::up(include_str!("../migrations/0007_seal.sql")),
        M::up(include_str!("../migrations/0008_agents.sql")),
        M::up(include_str!("../migrations/0009_picture.sql")),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_schema_matches_the_list() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        migrations().to_latest(&mut conn).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, LATEST_SCHEMA);
    }

    #[test]
    fn definition_is_valid() {
        migrations().validate().unwrap();
    }
}
