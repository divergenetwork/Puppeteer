//! What the puppets were handed, kept until the agent each is of reads
//! it: every puppet's queue, in the tool's database.
//!
//! The rules:
//!
//! 1. **Everything a puppet is handed is kept**: each message of a
//!    chat, each message that joins a run, and each structured
//!    decision, one [`Item`] apiece. A run of the puppet's own is
//!    handed nothing.
//! 2. **An item is kept once.** It is known by its puppet, its run and
//!    its place in that run, counted from 0 in the order the puppet
//!    was handed it. A puppet's hello states its open run in full, and
//!    what is kept of it already is not kept again.
//! 3. **A queue is one puppet's, and is read first in, first out.** An
//!    item read is read once, by whoever reads first.
//! 4. **An item read is kept while its run may be stated again**, so
//!    that it is not taken for a new one: until the puppet is known to
//!    be in another run, or in none.
//! 5. **An item that is not read stays**, whatever becomes of its run,
//!    until it is read or its puppet is deleted.
//! 6. **Each agent has one word of what it was told**: the last item a
//!    notice counted, when the last notice went, until when it is muted,
//!    and why its notices are refused, where they are. See [`notices`](crate::notices).

use std::collections::HashMap;

use diverge_sdk::container_proxy::inside::agent::run::request::{Message, Request};
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::{AgenticLoopChunk, UserStructuredDecisionsChunk, user_parts};
use diverge_sdk::shared::containers::structured_decisions::Decision;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row as _};

use crate::link::Key;
use crate::puppets::Owner;
use crate::store::failed;

/// The queues. `template` and `index` are the puppet; `run` and
/// `place` are where the item came: rule 2. `item` is the [`Item`], as
/// JSON. `read` is when it was read, null until it is: rules 3 to 5.
pub const REQUESTS: &str = "create table if not exists requests (
        id bigserial primary key,
        template text not null,
        index bigint not null,
        run text not null,
        place bigint not null,
        item text not null,
        received timestamptz not null default now(),
        read timestamptz,
        unique (template, index, run, place)
    )";

/// What each agent was told: rule 6. `told` is the `id` of the last
/// item a notice counted, `notified` when the last notice went,
/// `muted_until` when its mute ends, and `refused` why the last notice was
/// not taken, null once one is.
pub const OWNERS: &str = "create table if not exists owners (
        owner_template text not null,
        owner_index bigint not null,
        told bigint not null default 0,
        notified timestamptz,
        muted_until timestamptz,
        refused text,
        primary key (owner_template, owner_index)
    )";

/// One thing a puppet was handed: rule 1. As JSON, its `type` beside
/// what it is: `{"type":"chat","key":…,"content":[…]}`, or
/// `{"type":"structured_decisions","key":…,"content":[…],"questions":[…]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Item {
    /// One message.
    Chat(Message),
    /// One structured decision.
    StructuredDecisions(Decision),
}

impl Item {
    /// Everything a run began on, in the order it was handed: rule 1.
    pub fn handed(request: &Request) -> Vec<Item> {
        match request {
            Request::Chat { messages } => messages.iter().cloned().map(Item::Chat).collect(),
            Request::StructuredDecisions(decision) => vec![Item::StructuredDecisions(decision.clone())],
            Request::Autonomous => Vec::new(),
        }
    }

    /// The item, as the chunks a puppet says it back with: a
    /// message's parts, each under the message's key, or the one
    /// chunk that is a decision's.
    pub fn said_back(&self) -> Vec<AgenticLoopChunk> {
        match self {
            Item::Chat(message) => user_parts(&message.key, message.content.clone()),
            Item::StructuredDecisions(decision) => vec![AgenticLoopChunk::UserStructuredDecisions(UserStructuredDecisionsChunk { r#type: Default::default(), decision: decision.clone(), meta: None })],
        }
    }
}

/// One item, read from a queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    /// The run it came in.
    pub run: String,
    /// What it is.
    pub item: Item,
    /// When it came, in seconds since 1970.
    pub received: i64,
}

/// One notice, as it was counted: rule 6.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// What the agent had been told before it.
    pub before: i64,
    /// What it is told by it.
    pub told: i64,
    /// Each puppet with something new, by template and by index, and
    /// how many items its queue holds in all.
    pub puppets: Vec<(String, u64, u64)>,
}

/// A number, as the database keeps it.
fn signed(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

/// A number the database keeps signed, as it is: none is ever
/// negative.
fn unsigned(number: i64) -> u64 {
    u64::try_from(number).unwrap_or(0)
}

/// Keep `items` of the run `run` of the puppet `key`, each at its
/// place: rules 1 and 2. The answer is how many were not kept already.
pub async fn keep(pool: &PgPool, key: &Key, run: &str, items: &[(u64, Item)]) -> Result<u64, String> {
    let mut transaction = pool.begin().await.map_err(failed)?;
    let mut kept = 0;
    for (place, item) in items {
        let item = serde_json::to_string(item).map_err(|error| format!("what the puppet was handed is not JSON: {error}"))?;
        kept += sqlx::query("insert into requests (template, index, run, place, item) values ($1, $2, $3, $4, $5) on conflict (template, index, run, place) do nothing")
            .bind(&key.0)
            .bind(signed(key.1))
            .bind(run)
            .bind(signed(*place))
            .bind(item)
            .execute(&mut *transaction)
            .await
            .map_err(failed)?
            .rows_affected();
    }
    transaction.commit().await.map_err(failed)?;
    Ok(kept)
}

/// The puppet `key` is in the run `open` and no other, or in none:
/// what was read of any other run is kept no longer. Rule 4.
pub async fn tidy(pool: &PgPool, key: &Key, open: Option<&str>) -> Result<(), String> {
    sqlx::query("delete from requests where template = $1 and index = $2 and read is not null and ($3::text is null or run <> $3)").bind(&key.0).bind(signed(key.1)).bind(open).execute(pool).await.map_err(failed)?;
    Ok(())
}

/// Read up to `count` items of the queue of the puppet `key`, the
/// first that came first: rule 3.
pub async fn take(pool: &PgPool, key: &Key, count: u64) -> Result<Vec<Taken>, String> {
    let rows = sqlx::query(
        "update requests set read = now() where id in (select id from requests where template = $1 and index = $2 and read is null order by id limit $3 for update) \
         returning id, run, item, extract(epoch from received)::bigint as received",
    )
    .bind(&key.0)
    .bind(signed(key.1))
    .bind(signed(count))
    .fetch_all(pool)
    .await
    .map_err(failed)?;
    let mut taken = Vec::with_capacity(rows.len());
    for row in &rows {
        let item: String = row.try_get("item").map_err(failed)?;
        let item = serde_json::from_str(&item).map_err(|error| format!("what was kept of the puppet's queue does not read: {error}"))?;
        taken.push((row.try_get::<i64, _>("id").map_err(failed)?, Taken { run: row.try_get("run").map_err(failed)?, item, received: row.try_get("received").map_err(failed)? }));
    }
    // What an update returns is in no order of its own.
    taken.sort_by_key(|(id, _)| *id);
    Ok(taken.into_iter().map(|(_, taken)| taken).collect())
}

/// How many items the queue of the puppet `key` holds.
pub async fn waiting(pool: &PgPool, key: &Key) -> Result<u64, String> {
    sqlx::query_scalar::<_, i64>("select count(*) from requests where template = $1 and index = $2 and read is null").bind(&key.0).bind(signed(key.1)).fetch_one(pool).await.map(unsigned).map_err(failed)
}

/// How many items the queue of each puppet of `owner` holds: those
/// that hold any.
pub async fn queued(pool: &PgPool, owner: &Owner) -> Result<HashMap<Key, u64>, String> {
    let rows = sqlx::query(
        "select r.template, r.index, count(*) as queued from requests r join puppets p on p.template = r.template and p.index = r.index \
         where p.owner_template = $1 and p.owner_index = $2 and r.read is null group by r.template, r.index",
    )
    .bind(&owner.template)
    .bind(signed(owner.index))
    .fetch_all(pool)
    .await
    .map_err(failed)?;
    rows.iter().map(|row| Ok(((row.try_get("template")?, unsigned(row.try_get("index")?)), unsigned(row.try_get("queued")?)))).collect::<Result<_, sqlx::Error>>().map_err(failed)
}

/// The seconds from now until the agent of the row `o` may be sent a
/// notice, one sent no sooner than `$1` seconds after the last and not
/// while it is muted: none or fewer, now.
macro_rules! wait {
    () => {
        "(greatest(coalesce(extract(epoch from o.notified)::float8 + $1, 0), coalesce(extract(epoch from o.muted_until)::float8, 0)) - extract(epoch from now())::float8)"
    };
}

/// Every agent with an item no notice has counted, and the seconds
/// until it may be sent one, where `every` is the seconds between an
/// agent's notices: rule 6.
pub async fn due(pool: &PgPool, every: f64) -> Result<Vec<(Owner, f64)>, String> {
    let rows = sqlx::query(concat!(
        "select p.owner_template, p.owner_index, ",
        wait!(),
        " as wait from requests r join puppets p on p.template = r.template and p.index = r.index \
         left join owners o on o.owner_template = p.owner_template and o.owner_index = p.owner_index \
         where r.read is null and r.id > coalesce(o.told, 0) group by p.owner_template, p.owner_index, o.notified, o.muted_until"
    ))
    .bind(every)
    .fetch_all(pool)
    .await
    .map_err(failed)?;
    rows.iter().map(|row| Ok((Owner { template: row.try_get("owner_template")?, index: unsigned(row.try_get("owner_index")?) }, row.try_get("wait")?))).collect::<Result<_, sqlx::Error>>().map_err(failed)
}

/// Count the notice `owner` is due, and mark it sent: rule 6. `None`
/// where it may be sent none yet, or has nothing new to be told. What
/// is counted is counted once: an item that comes after is the next
/// notice's.
pub async fn notice(pool: &PgPool, owner: &Owner, every: f64) -> Result<Option<Notice>, String> {
    let mut transaction = pool.begin().await.map_err(failed)?;
    sqlx::query("insert into owners (owner_template, owner_index) values ($1, $2) on conflict do nothing").bind(&owner.template).bind(signed(owner.index)).execute(&mut *transaction).await.map_err(failed)?;
    // The row is held from here, so a mute waits for this, or this for it.
    let row = sqlx::query(concat!("select o.told, ", wait!(), " as wait from owners o where o.owner_template = $2 and o.owner_index = $3 for update")).bind(every).bind(&owner.template).bind(signed(owner.index)).fetch_one(&mut *transaction).await.map_err(failed)?;
    let (before, wait): (i64, f64) = (row.try_get("told").map_err(failed)?, row.try_get("wait").map_err(failed)?);
    if wait > 0.0 {
        return Ok(None);
    }
    let rows = sqlx::query(
        "select r.template, r.index, count(*) as queued, max(r.id) as last from requests r join puppets p on p.template = r.template and p.index = r.index \
         where p.owner_template = $1 and p.owner_index = $2 and r.read is null group by r.template, r.index having max(r.id) > $3 order by r.template, r.index",
    )
    .bind(&owner.template)
    .bind(signed(owner.index))
    .bind(before)
    .fetch_all(&mut *transaction)
    .await
    .map_err(failed)?;
    let mut told = before;
    let mut puppets = Vec::with_capacity(rows.len());
    for row in &rows {
        told = told.max(row.try_get("last").map_err(failed)?);
        puppets.push((row.try_get("template").map_err(failed)?, unsigned(row.try_get("index").map_err(failed)?), unsigned(row.try_get("queued").map_err(failed)?)));
    }
    if puppets.is_empty() {
        return Ok(None);
    }
    sqlx::query("update owners set told = $3, notified = now() where owner_template = $1 and owner_index = $2").bind(&owner.template).bind(signed(owner.index)).bind(told).execute(&mut *transaction).await.map_err(failed)?;
    transaction.commit().await.map_err(failed)?;
    Ok(Some(Notice { before, told, puppets }))
}

/// The notice `notice` did not reach `owner`: what it counted is
/// counted by none, and is the next notice's. One that another notice
/// has followed is left as it is.
pub async fn untell(pool: &PgPool, owner: &Owner, notice: &Notice) -> Result<(), String> {
    sqlx::query("update owners set told = $3 where owner_template = $1 and owner_index = $2 and told = $4").bind(&owner.template).bind(signed(owner.index)).bind(notice.before).bind(notice.told).execute(pool).await.map_err(failed)?;
    Ok(())
}

/// Keep why `owner` was sent no notice, or that one got through.
pub async fn refused(pool: &PgPool, owner: &Owner, why: Option<&str>) -> Result<(), String> {
    sqlx::query("update owners set refused = $3 where owner_template = $1 and owner_index = $2").bind(&owner.template).bind(signed(owner.index)).bind(why).execute(pool).await.map_err(failed)?;
    Ok(())
}

/// Why `owner` is sent no notice, where the last was refused.
pub async fn refusal(pool: &PgPool, owner: &Owner) -> Result<Option<String>, String> {
    let kept: Option<Option<String>> = sqlx::query_scalar("select refused from owners where owner_template = $1 and owner_index = $2").bind(&owner.template).bind(signed(owner.index)).fetch_optional(pool).await.map_err(failed)?;
    Ok(kept.flatten())
}

/// Mute `owner` for `seconds` from now, whatever it was muted until
/// before: when the mute ends, in seconds since 1970.
pub async fn mute(pool: &PgPool, owner: &Owner, seconds: u64) -> Result<i64, String> {
    sqlx::query_scalar(
        "insert into owners (owner_template, owner_index, muted_until) values ($1, $2, now() + make_interval(secs => $3)) \
         on conflict (owner_template, owner_index) do update set muted_until = excluded.muted_until returning extract(epoch from muted_until)::bigint",
    )
    .bind(&owner.template)
    .bind(signed(owner.index))
    .bind(seconds as f64)
    .fetch_one(pool)
    .await
    .map_err(failed)
}

/// Mute `owner` no longer.
pub async fn unmute(pool: &PgPool, owner: &Owner) -> Result<(), String> {
    sqlx::query("update owners set muted_until = null where owner_template = $1 and owner_index = $2").bind(&owner.template).bind(signed(owner.index)).execute(pool).await.map_err(failed)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn chat(key: &str, text: &str) -> Item {
        serde_json::from_value(json!({ "type": "chat", "key": key, "content": [{ "type": "text", "text": text }] })).expect("a message")
    }

    fn decision() -> Item {
        serde_json::from_value(json!({ "type": "structured_decisions", "key": "d", "content": [{ "type": "text", "text": "which?" }], "questions": [{ "type": "noul", "id": "q", "instructions": [] }] })).expect("a decision")
    }

    #[test]
    fn an_item_is_what_a_run_was_handed_and_is_said_back_as_its_user_chunks() {
        let request: Request = serde_json::from_value(json!({ "type": "chat", "messages": [{ "key": "a", "content": [{ "type": "text", "text": "one" }, { "type": "text", "text": "two" }] }, { "key": "b", "content": [] }] })).expect("a chat");
        let handed = Item::handed(&request);
        assert_eq!(handed.len(), 2);
        assert_eq!(serde_json::to_value(&handed[0]).expect("JSON")["type"], "chat");
        // A message is said back as one chunk for each of its parts, under its key.
        let said = serde_json::to_value(handed[0].said_back()).expect("JSON");
        assert_eq!(said, json!([{ "type": "user_text_content", "key": "a", "text": "one" }, { "type": "user_text_content", "key": "a", "text": "two" }]));
        assert!(handed[1].said_back().is_empty());
        // A decision is one item, said back as one chunk.
        let asked = decision();
        let Item::StructuredDecisions(inner) = &asked else { panic!("a decision") };
        assert_eq!(Item::handed(&Request::StructuredDecisions(inner.clone())), vec![asked.clone()]);
        let said = serde_json::to_value(asked.said_back()).expect("JSON");
        assert_eq!((said[0]["type"].clone(), said[0]["key"].clone(), said.as_array().map(Vec::len)), (json!("user_structured_decisions"), json!("d"), Some(1)));
        // A run of the puppet's own is handed nothing.
        assert!(Item::handed(&Request::Autonomous).is_empty());
    }

    /// Everything the queue asks of the database, against a real one:
    /// run with `PUPPETEER_TEST_POSTGRES` set to the URL of a database
    /// that may be written to. Without it, nothing is tested here.
    #[test]
    fn the_queue_is_kept_read_and_told_of_in_the_database() {
        let Ok(url) = std::env::var("PUPPETEER_TEST_POSTGRES") else { return };
        tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime").block_on(async {
            let pool = PgPool::connect(&url).await.expect("the database");
            for statement in ["drop table if exists requests, owners, puppets", crate::puppets::STATEMENT, REQUESTS, OWNERS] {
                sqlx::query(statement).execute(&pool).await.expect("a table");
            }
            let owner = Owner { template: "o".to_string(), index: 4 };
            for (name, template, index) in [("one", "t", 0_i64), ("two", "t", 1), ("three", "u", 0)] {
                sqlx::query("insert into puppets (agent_name, owner_template, owner_index, mode, template, index, extra_memory, extra_disk, made) values ($1, 'o', 4, 'lazy', $2, $3, 0, 0, true)").bind(name).bind(template).bind(index).execute(&pool).await.expect("a puppet");
            }
            let (first, second): (Key, Key) = (("t".to_string(), 0), ("t".to_string(), 1));
            // Nothing kept: nobody is due anything.
            assert!(due(&pool, 60.0).await.expect("due").is_empty());
            // Kept once: what a hello states again is not kept again.
            let items = [(0, chat("a", "one")), (1, chat("b", "two"))];
            assert_eq!(keep(&pool, &first, "r", &items).await, Ok(2));
            assert_eq!(keep(&pool, &first, "r", &[items[0].clone(), items[1].clone(), (2, chat("c", "three"))]).await, Ok(1));
            assert_eq!(keep(&pool, &second, "s", &[(0, decision())]).await, Ok(1));
            assert_eq!((waiting(&pool, &first).await, waiting(&pool, &second).await), (Ok(3), Ok(1)));
            assert_eq!(queued(&pool, &owner).await.expect("queued"), HashMap::from([(first.clone(), 3), (second.clone(), 1)]));
            // The agent is due a notice now, and it counts every puppet with something new.
            let waits = due(&pool, 60.0).await.expect("due");
            assert!(matches!(waits.as_slice(), [(due, wait)] if *due == owner && *wait <= 0.0));
            let sent = notice(&pool, &owner, 60.0).await.expect("a notice").expect("one due");
            assert_eq!((sent.before, sent.puppets.clone()), (0, vec![("t".to_string(), 0, 3), ("t".to_string(), 1, 1)]));
            // Counted once: nothing is due, and none is sent.
            assert!(due(&pool, 60.0).await.expect("due").is_empty());
            // One more comes: the next notice waits out the rest of the minute, and is sent none before.
            assert_eq!(keep(&pool, &second, "s2", &[(0, chat("d", "four"))]).await, Ok(1));
            let waits = due(&pool, 60.0).await.expect("due");
            assert!(matches!(waits.as_slice(), [(due, wait)] if *due == owner && *wait > 55.0 && *wait <= 60.0));
            assert_eq!(notice(&pool, &owner, 60.0).await, Ok(None));
            // With no minute to wait, it is sent, and counts only the puppet with something new, with its whole queue.
            let next = notice(&pool, &owner, 0.0).await.expect("a notice").expect("one due");
            assert_eq!((next.before, next.puppets.clone()), (sent.told, vec![("t".to_string(), 1, 2)]));
            // A notice that did not arrive is counted by none, and is due again; one followed by another is left.
            untell(&pool, &owner, &sent).await.expect("untold");
            assert!(due(&pool, 0.0).await.expect("due").is_empty());
            untell(&pool, &owner, &next).await.expect("untold");
            assert_eq!(due(&pool, 0.0).await.expect("due").len(), 1);
            // Why a notice was refused is kept until one gets through.
            assert_eq!(refusal(&pool, &owner).await, Ok(None));
            refused(&pool, &owner, Some("ask first")).await.expect("kept");
            assert_eq!(refusal(&pool, &owner).await, Ok(Some("ask first".to_string())));
            refused(&pool, &owner, None).await.expect("kept");
            assert_eq!(refusal(&pool, &owner).await, Ok(None));
            // Muted: due only when the mute ends, however long ago the last notice went. Muted again, the mute is the new one.
            let until = mute(&pool, &owner, 3600).await.expect("muted");
            let waits = due(&pool, 0.0).await.expect("due");
            assert!(matches!(waits.as_slice(), [(_, wait)] if *wait > 3590.0 && *wait <= 3600.0));
            assert_eq!(notice(&pool, &owner, 0.0).await, Ok(None));
            assert!(mute(&pool, &owner, 60).await.expect("muted") < until);
            assert!(matches!(due(&pool, 0.0).await.expect("due").as_slice(), [(_, wait)] if *wait > 50.0 && *wait <= 60.0));
            unmute(&pool, &owner).await.expect("unmuted");
            assert!(matches!(due(&pool, 0.0).await.expect("due").as_slice(), [(_, wait)] if *wait <= 0.0));
            // Read first in, first out, each once.
            let read = take(&pool, &first, 2).await.expect("read");
            assert_eq!(read.iter().map(|taken| (taken.run.as_str(), taken.item.clone())).collect::<Vec<_>>(), vec![("r", chat("a", "one")), ("r", chat("b", "two"))]);
            assert!(read[0].received > 1_700_000_000);
            assert_eq!(take(&pool, &first, 5).await.expect("read").iter().map(|taken| taken.item.clone()).collect::<Vec<_>>(), vec![chat("c", "three")]);
            assert!(take(&pool, &first, 1).await.expect("read").is_empty());
            assert_eq!(waiting(&pool, &first).await, Ok(0));
            // What was read is not kept again while its run is stated, and is kept no longer once another run is.
            assert_eq!(keep(&pool, &first, "r", &items).await, Ok(0));
            tidy(&pool, &first, Some("r")).await.expect("tidied");
            assert_eq!(keep(&pool, &first, "r", &items).await, Ok(0));
            tidy(&pool, &first, None).await.expect("tidied");
            assert_eq!(keep(&pool, &first, "r", &items[..1]).await, Ok(1));
            // What was not read stays, whatever run the puppet is in.
            tidy(&pool, &second, None).await.expect("tidied");
            assert_eq!(waiting(&pool, &second).await, Ok(2));
            // A puppet forgotten takes its queue with it.
            crate::puppets::forget(&pool, "two").await.expect("forgotten");
            assert_eq!((waiting(&pool, &second).await, waiting(&pool, &first).await), (Ok(0), Ok(1)));
        });
    }
}
