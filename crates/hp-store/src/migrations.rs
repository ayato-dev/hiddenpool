use rusqlite_migration::{M, Migrations};

/// The schema version a database has after every migration below is applied.
pub const LATEST_SCHEMA: i64 = 13;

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
        M::up(include_str!("../migrations/0010_rights.sql")),
        M::up(include_str!("../migrations/0011_presets.sql")),
        M::up(include_str!("../migrations/0012_at_home.sql")),
        M::up(include_str!("../migrations/0015_new_address.sql")),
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

    /// An agent let in by an older version may do what it might before.
    #[test]
    fn the_levels_of_agents_become_rights() {
        use hp_domain::agent::{Area, Rights, Rule};

        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        migrations().to_version(&mut conn, 9).unwrap();
        for (number, level) in ["look", "work", "all"].into_iter().enumerate() {
            let id = format!("{number:036}");
            let row = (&id, level, vec![u8::try_from(number).unwrap(); 32]);
            conn.execute(
                "INSERT INTO agent (id, name, name_key, level, key_hash, hint, created_at) \
                 VALUES (?1, ?2, ?2, ?2, ?3, 'abcd', 0)",
                row,
            )
            .unwrap();
            conn.execute(
                "INSERT INTO agent_allowed (agent_id, command) VALUES (?1, 'profile_launch')",
                [&id],
            )
            .unwrap();
        }
        migrations().to_latest(&mut conn).unwrap();
        let rights = |level: &str| -> Rights {
            let one = "SELECT rights FROM agent WHERE name = ?1";
            let text: String = conn.query_row(one, [level], |row| row.get(0)).unwrap();
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(rights("work"), Rights::default());
        let look = Rights::all(Rule::Deny).with(Area::See, Rule::Allow);
        assert_eq!(rights("look"), look.with(Area::ReadPages, Rule::Allow));
        let all = Rights::all(Rule::Allow).with(Area::Cookies, Rule::Ask);
        assert_eq!(rights("all"), all.with(Area::Delete, Rule::Ask));
        let wish = "SELECT DISTINCT command FROM agent_allowed";
        let wish: String = conn.query_row(wish, [], |row| row.get(0)).unwrap();
        assert_eq!(wish, "profile_launch_direct");
    }

    #[test]
    fn definition_is_valid() {
        migrations().validate().unwrap();
    }
}
