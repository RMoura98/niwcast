//! Saved conversations, in SQLite under this feature's own folder.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Chat/Service/ChatHistoryStore.swift
use crate::{
    chat::{Entry, Session, State},
    types::non_empty,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

pub struct History(Connection);

/// One saved chat in a list.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub updated: i64,
    pub pinned: bool,
    pub named: bool,
}

const FAILED: &str = "The saved chats could not be read.";
type Res<T> = Result<T, String>;

fn sql<T>(r: rusqlite::Result<T>) -> Res<T> {
    r.map_err(|_| FAILED.into())
}

impl History {
    /// A damaged file is set aside, and the message says so.
    pub fn open(dir: &Path) -> Res<(Self, Option<String>)> {
        let path = dir.join("chats.db");
        match Self::try_open(&path) {
            Ok(h) => Ok((h, None)),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt) =>
            {
                for end in ["db", "db-wal", "db-shm"] {
                    let _ = std::fs::rename(path.with_extension(end), path.with_extension(format!("damaged.{end}")));
                }
                let note = "The saved chats were damaged. The file was set aside, and the list starts empty.";
                Ok((sql(Self::try_open(&path))?, Some(note.into())))
            }
            Err(_) => Err(FAILED.into()),
        }
    }

    fn try_open(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        db.execute_batch(
            "pragma journal_mode = wal; pragma secure_delete = on; pragma foreign_keys = on;
             create table if not exists chats(
               id text primary key, created integer not null, updated integer not null, title text not null, preview text not null,
               custom text, generated text, pinned integer not null default 0, model text, preset text, scope text);
             create index if not exists chats_updated on chats(updated);
             create table if not exists entries(
               chat text not null references chats(id) on delete cascade, seq integer not null, text text not null, body text not null,
               primary key(chat, seq)) without rowid;",
        )?;
        Ok(Self(db))
    }

    /// Writes the chat and its last two entries: a turn only ever adds or changes those.
    pub fn save(&mut self, s: &Session) -> Res<()> {
        self.write(s, s.entries.len().saturating_sub(2))
    }

    fn write(&mut self, s: &Session, from: usize) -> Res<()> {
        let text = |v: &dyn erased::Json| v.json();
        sql((|| {
            let tx = self.0.transaction()?;
            tx.execute(
                "insert into chats(id, created, updated, title, preview, model, preset, scope) values(?1,?2,?3,?4,?5,?6,?7,?8)
                 on conflict(id) do update set updated=?3, title=?4, preview=?5, model=?6, preset=?7, scope=?8",
                params![s.id, s.created, s.updated, s.title(), s.preview(), text(&s.model), text(&s.preset), text(&s.scope)],
            )?;
            let len = s.entries.len();
            tx.execute("delete from entries where chat=?1 and seq>=?2", params![s.id, len])?;
            for (i, e) in s.entries.iter().enumerate().skip(from) {
                tx.execute("replace into entries(chat, seq, text, body) values(?1,?2,?3,?4)", params![s.id, i, e.text, text(e)])?;
            }
            tx.commit()
        })())
    }

    pub fn load(&self, id: &str) -> Res<Option<Session>> {
        fn parse<T: serde::de::DeserializeOwned + Default>(v: Option<String>) -> T {
            v.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
        }
        let found = sql(self
            .0
            .query_row("select created, updated, model, preset, scope from chats where id=?1", [id], |r| {
                Ok(Session {
                    id: id.into(),
                    created: r.get(0)?,
                    updated: r.get(1)?,
                    model: parse(r.get(2)?),
                    preset: parse(r.get(3)?),
                    scope: parse(r.get(4)?),
                    entries: vec![],
                })
            })
            .optional())?;
        let Some(mut s) = found else { return Ok(None) };
        s.entries = sql((|| {
            let mut q = self.0.prepare_cached("select body from entries where chat=?1 order by seq")?;
            let rows = q.query_map([id], |r| r.get::<_, String>(0))?;
            rows.map(|r| r.map(|b| parse::<Entry>(Some(b)))).collect()
        })())?;
        for e in s.entries.iter_mut().filter(|e| e.state == State::Streaming) {
            // Niwcast stopped while it was being written.
            e.finish(Err("Response interrupted.".into()));
        }
        Ok(Some(s))
    }

    /// Newest first, pinned above. A query looks in names and in everything said.
    pub fn list(&self, query: &str, limit: usize) -> Res<Vec<Item>> {
        let like = non_empty(query).map(|q| format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")));
        sql((|| {
            let mut q = self.0.prepare_cached(
                "select id, coalesce(custom, generated, title), preview, updated, pinned, custom is not null or generated is not null
                 from chats c where ?1 is null or coalesce(custom, generated, title) like ?1 escape '\\'
                   or exists(select 1 from entries e where e.chat=c.id and e.text like ?1 escape '\\')
                 order by pinned desc, updated desc limit ?2",
            )?;
            let rows = q.query_map(params![like, limit], |r| {
                Ok(Item {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    preview: r.get(2)?,
                    updated: r.get(3)?,
                    pinned: r.get(4)?,
                    named: r.get(5)?,
                })
            })?;
            rows.collect()
        })())
    }

    pub fn item(&self, id: &str) -> Option<Item> {
        self.0
            .query_row(
                "select id, coalesce(custom, generated, title), preview, updated, pinned, custom is not null or generated is not null
                 from chats where id=?1",
                [id],
                |r| {
                    Ok(Item {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        preview: r.get(2)?,
                        updated: r.get(3)?,
                        pinned: r.get(4)?,
                        named: r.get(5)?,
                    })
                },
            )
            .ok()
    }

    pub fn latest(&self) -> Option<(String, i64)> {
        self.0.query_row("select id, updated from chats order by updated desc limit 1", [], |r| Ok((r.get(0)?, r.get(1)?))).ok()
    }

    /// An empty name goes back to the generated one.
    pub fn rename(&self, id: &str, name: &str) -> Res<()> {
        sql(self.0.execute("update chats set custom=?2 where id=?1", params![id, non_empty(name)])).map(drop)
    }
    pub fn set_generated(&self, id: &str, name: &str) -> Res<()> {
        sql(self.0.execute("update chats set generated=?2 where id=?1", params![id, name])).map(drop)
    }
    pub fn set_pinned(&self, id: &str, pinned: bool) -> Res<()> {
        sql(self.0.execute("update chats set pinned=?2 where id=?1", params![id, pinned])).map(drop)
    }
    pub fn delete(&self, id: &str) -> Res<()> {
        sql(self.0.execute("delete from chats where id=?1", [id])).map(drop)
    }
    /// Pinned chats stay.
    pub fn delete_all(&self) -> Res<usize> {
        sql(self.0.execute("delete from chats where pinned=0", []))
    }
    /// Pinned chats stay, however old.
    pub fn prune(&self, before: i64) -> Res<usize> {
        sql(self.0.execute("delete from chats where pinned=0 and updated<?1", [before]))
    }

    /// Every chat with all its entries, for a backup.
    pub fn export(&self) -> Res<BTreeMap<String, Value>> {
        let ids: Vec<(String, Option<String>, Option<String>, bool)> = sql((|| {
            let mut q = self.0.prepare("select id, custom, generated, pinned from chats")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect()
        })())?;
        let mut out = BTreeMap::new();
        for (id, custom, generated, pinned) in ids {
            if let Some(s) = self.load(&id)? {
                let kept = json!({
                    "created": s.created, "updated": s.updated, "model": s.model, "preset": s.preset, "scope": s.scope,
                    "entries": s.entries, "custom": custom, "generated": generated, "pinned": pinned,
                });
                out.insert(id, kept);
            }
        }
        Ok(out)
    }

    pub fn import(&mut self, id: &str, v: &Value) -> Res<()> {
        fn part<T: serde::de::DeserializeOwned>(v: &Value) -> Res<T> {
            serde_json::from_value(v.clone()).map_err(|_| "That is not a saved chat.".to_string())
        }
        let entries: Vec<Entry> = part(&v["entries"])?;
        if entries.is_empty() || id.is_empty() {
            return Err("That is not a saved chat.".into());
        }
        let s = Session {
            id: id.into(),
            created: part(&v["created"])?,
            updated: part(&v["updated"])?,
            model: part(&v["model"])?,
            preset: part(&v["preset"])?,
            scope: part::<Option<_>>(&v["scope"])?.unwrap_or_default(),
            entries,
        };
        self.delete(id)?;
        self.write(&s, 0)?;
        sql(self.0.execute(
            "update chats set custom=?2, generated=?3, pinned=?4 where id=?1",
            params![id, v["custom"].as_str(), v["generated"].as_str(), v["pinned"].as_bool().unwrap_or(false)],
        ))
        .map(drop)
    }
}

mod erased {
    pub trait Json {
        fn json(&self) -> String;
    }
    impl<T: serde::Serialize> Json for T {
        fn json(&self) -> String {
            serde_json::to_string(self).unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(q: &str, updated: i64) -> Session {
        let mut s = Session::new();
        s.updated = updated;
        s.entries = vec![Entry::question(q, vec![], vec![]), Entry::reply()];
        s
    }

    #[test]
    fn round_trip_search_and_retention() {
        let dir = crate::testing::dir();
        let (mut h, _) = History::open(&dir).unwrap();
        let (mut a, b) = (chat("about 100% cotton", 1), chat("dogs", 2));
        h.save(&a).unwrap();
        h.save(&b).unwrap();
        assert_eq!(h.load(&a.id).unwrap().unwrap().entries[1].error.as_deref(), Some("Response interrupted."));
        a.entries[1].text = "wool".into();
        a.entries[1].finish(Ok(()));
        h.save(&a).unwrap();
        assert_eq!(h.load(&a.id).unwrap().unwrap(), a);
        assert_eq!(h.list("100%", 9).unwrap().len(), 1);
        assert_eq!(h.list("WOOL", 9).unwrap()[0].id, a.id);
        assert!(h.list("%", 9).unwrap().len() == 1, "a wildcard is just a character");
        h.set_generated(&a.id, "Cotton").unwrap();
        h.rename(&a.id, "Mine").unwrap();
        assert_eq!(h.item(&a.id).unwrap().title, "Mine");
        h.rename(&a.id, " ").unwrap();
        assert_eq!(h.item(&a.id).unwrap().title, "Cotton");
        h.set_pinned(&a.id, true).unwrap();
        assert_eq!(h.list("", 9).unwrap()[0].id, a.id);
        let mut all = h.export().unwrap();
        let kept = all.remove(&a.id).unwrap();
        h.delete(&a.id).unwrap();
        h.import(&a.id, &kept).unwrap();
        assert_eq!((h.load(&a.id).unwrap().unwrap(), h.item(&a.id).unwrap().pinned), (a.clone(), true));
        assert!(h.import("x", &json!({ "entries": [] })).is_err());
        assert_eq!(h.prune(100).unwrap(), 1);
        assert!(h.load(&b.id).unwrap().is_none());
        assert_eq!(h.delete_all().unwrap(), 0);
        h.delete(&a.id).unwrap();
        assert!(h.latest().is_none());
        assert_eq!(h.0.query_row("select count(*) from entries", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let dir = crate::testing::dir();
        std::fs::write(dir.join("chats.db"), "not a database, but long enough to look like one".repeat(50)).unwrap();
        let (h, note) = History::open(&dir).unwrap();
        assert!(note.is_some() && h.latest().is_none() && dir.join("chats.damaged.db").exists());
    }
}
