use rusqlite_migration::{M, Migrations};

/// The schema version a database has after every migration below is applied.
pub const LATEST_SCHEMA: i64 = 15;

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
        M::up(include_str!("../migrations/0013_traces.sql")),
        M::up(include_str!("../migrations/0014_new_address.sql")),
        M::up(include_str!("../migrations/0015_deleted_extensions.sql")),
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

    /// What earlier versions have written about profiles that hide it.
    #[test]
    fn the_traces_of_disposable_and_protected_profiles_go() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        migrations().to_version(&mut conn, 12).unwrap();
        let ids = [1, 2, 3, 4].map(|number| format!("{number:036}"));
        let [plain, disposable, sealed, gone] = &ids;
        conn.execute_batch(&format!(
            "INSERT INTO profile (id, name, name_key, dir_name, engine, engine_version, route_id, \
             pinned, kind, launch_mode, skip_direct_prompt, launch, launch_schema, created_at, \
             updated_at) SELECT value, value, value, value, 'aliasmode', '1', route.id, 0, \
             iif(value = '{disposable}', 'disposable', 'persistent'), 'normal', 0, '{{}}', 1, 0, 0 \
             FROM json_each('[\"{plain}\", \"{disposable}\", \"{sealed}\"]'), route;
             UPDATE profile SET sealed = 1, kind = NULL WHERE id = '{sealed}';
             INSERT INTO identity_history SELECT id, id, 1, '{{}}', 'fit', 0 FROM profile;"
        ))
        .unwrap();
        for about in [
            vec![],
            vec![plain],
            vec![disposable],
            vec![sealed],
            vec![plain, disposable],
            vec![gone],
        ] {
            conn.execute(
                "INSERT INTO agent_journal (at, agent, command, profiles, site, params, took_ms) \
                 VALUES (0, 'a', 'b', ?1, 'https://a.example', '{\"x\":1}', 0)",
                [serde_json::to_string(&about).unwrap()],
            )
            .unwrap();
        }
        migrations().to_latest(&mut conn).unwrap();
        let rows = |sql: &str| -> Vec<(String, bool, String)> {
            let mut rows = conn.prepare(sql).unwrap();
            let rows = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
            rows.unwrap().map(Result::unwrap).collect()
        };
        let kept = "{\"x\":1}".to_owned();
        let list = |ids: &[&String]| serde_json::to_string(ids).unwrap();
        let journal = "SELECT profiles, site IS NULL, params FROM agent_journal ORDER BY id";
        assert_eq!(
            rows(journal),
            [
                (list(&[]), false, kept.clone()),
                (list(&[plain]), false, kept),
                (list(&[sealed]), true, "{}".to_owned()),
                (list(&[plain]), true, "{}".to_owned()),
                (list(&[gone]), true, "{}".to_owned()),
            ]
        );
        let history = "SELECT profile_id, 0, '' FROM identity_history ORDER BY profile_id";
        let of: Vec<_> = rows(history).into_iter().map(|row| row.0).collect();
        assert_eq!(of, [plain.clone(), sealed.clone()]);
    }

    #[test]
    fn definition_is_valid() {
        migrations().validate().unwrap();
    }
}
