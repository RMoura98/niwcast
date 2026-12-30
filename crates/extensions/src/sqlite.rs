//! `node:sqlite` for extensions, reading only: one query on one file per call. Extensions use it to look
//! into the database of another app (browser history, VS Code's recent projects).

use crate::node::{bytes, encoded, NodeError};
use rusqlite::{limits::Limit, types::{Value as Sql, ValueRef}, Connection, OpenFlags, Statement};
use serde_json::{json, Map, Value};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const TIME_LIMIT: Duration = Duration::from_secs(20);
/// Rows are copied into the engine, which has 256 MB for everything.
const ANSWER_LIMIT: usize = 48 << 20;
/// The largest whole number JavaScript holds exactly.
const SAFE: i64 = (1 << 53) - 1;

fn failed(e: impl std::fmt::Display) -> NodeError {
    NodeError::new("ERR_SQLITE_ERROR", e.to_string())
}

/// `parameters` is a list for `?` or an object for `:name`, `@name` and `$name`.
pub fn query(path: &Path, sql: &str, parameters: &Value, first: bool, cancel: &Arc<AtomicBool>) -> Result<Value, NodeError> {
    // No URI flag: a name like `file:x?mode=rwc` stays a plain name.
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(failed)?;
    // `ATTACH` would open files nobody was asked about.
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0).map_err(failed)?;
    db.busy_timeout(Duration::from_secs(1)).map_err(failed)?;
    let (until, cancel) = (Instant::now() + TIME_LIMIT, cancel.clone());
    db.progress_handler(10_000, Some(move || Instant::now() > until || cancel.load(Ordering::Relaxed)));

    let mut statement = db.prepare(sql).map_err(failed)?;
    if !statement.readonly() {
        return Err(failed("Extensions can only read databases in Niwcast."));
    }
    bind(&mut statement, parameters)?;
    let names: Vec<String> = statement.column_names().into_iter().map(Into::into).collect();
    let (mut list, mut size) = (Vec::new(), 0);
    let mut rows = statement.raw_query();
    while let Some(row) = rows.next().map_err(failed)? {
        let mut found = Map::new();
        for (i, name) in names.iter().enumerate() {
            let value = row.get_ref(i).map_err(failed)?;
            size += name.len() + 16;
            found.insert(name.clone(), match value {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) if n.abs() > SAFE => json!({ "$big": n.to_string() }),
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(n) => json!(n),
                ValueRef::Text(t) => { size += t.len(); json!(String::from_utf8_lossy(t)) }
                ValueRef::Blob(b) => { size += b.len() * 4 / 3; json!({ "$bytes": encoded(b) }) }
            });
        }
        if size > ANSWER_LIMIT {
            return Err(failed("The answer is too large. Ask for fewer rows."));
        }
        list.push(Value::Object(found));
        if first {
            break;
        }
    }
    Ok(Value::Array(list))
}

fn bind(statement: &mut Statement, parameters: &Value) -> Result<(), NodeError> {
    match parameters {
        Value::Array(list) => list.iter().enumerate().try_for_each(|(i, v)| statement.raw_bind_parameter(i + 1, value(v)).map_err(failed)),
        Value::Object(map) => map.iter().try_for_each(|(name, v)| {
            let spellings = [name.clone(), format!(":{name}"), format!("@{name}"), format!("${name}")];
            let index = spellings.iter().find_map(|n| statement.parameter_index(n).ok().flatten());
            let index = index.ok_or_else(|| failed(format!("Unknown named parameter '{name}'")))?;
            statement.raw_bind_parameter(index, value(v)).map_err(failed)
        }),
        _ => Ok(()),
    }
}

fn value(v: &Value) -> Sql {
    match v {
        Value::Bool(b) => Sql::Integer(*b as i64),
        Value::Number(n) => n.as_i64().map(Sql::Integer).unwrap_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => Sql::Text(s.clone()),
        Value::Object(o) if o.contains_key("$bytes") => Sql::Blob(bytes(o.get("$bytes"))),
        Value::Object(o) => o.get("$big").and_then(Value::as_str).and_then(|n| n.parse().ok()).map_or(Sql::Null, Sql::Integer),
        _ => Sql::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_never_writes() {
        let file = std::env::temp_dir().join(format!("niwcast-sqlite-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let db = Connection::open(&file).unwrap();
        db.execute_batch("create table t(a, b, c); insert into t values (1, 'x', x'01ff'), (9007199254740993, null, 1.5);").unwrap();
        drop(db);
        let before = std::fs::read(&file).unwrap();
        let ask = |sql: &str, p: Value| query(&file, sql, &p, false, &Arc::default());
        assert_eq!(ask("select * from t", json!([])).unwrap(), json!([{"a":1,"b":"x","c":{"$bytes":"Af8="}},{"a":{"$big":"9007199254740993"},"b":null,"c":1.5}]));
        assert_eq!(ask("select b from t where a = ?", json!([1])).unwrap(), json!([{"b":"x"}]));
        assert_eq!(ask("select b from t where a = $id", json!({"id":1})).unwrap(), json!([{"b":"x"}]));
        for sql in ["insert into t values (1,2,3)", "drop table t", "attach '/tmp/other.db' as o", "vacuum into '/tmp/copy.db'", "select load_extension('x')"] {
            assert!(ask(sql, json!([])).is_err(), "{sql}");
        }
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let endless = "with recursive n(x) as (select 1 union all select x + 1 from n) select count(*) from n";
        let stop = Arc::new(AtomicBool::new(true));
        assert!(query(&file, endless, &json!([]), false, &stop).is_err());
        assert!(query(Path::new("/nowhere/none.db"), "select 1", &json!([]), false, &Arc::default()).is_err());
        let _ = std::fs::remove_file(&file);
    }
}
