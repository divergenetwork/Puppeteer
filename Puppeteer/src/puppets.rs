//! The puppets this tool made, in its database.
//!
//! The civilization keeps the puppets themselves: each is an agent there.
//! What is kept here is whose each one is:
//!
//! 1. **A puppet is an agent's**: the one that made it, by its
//!    template and its number, which the civilization states of every call
//!    and no agent can forge. An agent lists and deletes its own, and
//!    sees no other's.
//! 2. **A puppet is known as the civilization knows it**: by its template's
//!    id and its number among the agents of that template. It has no
//!    name of this tool's.
//! 3. **A row is written before the civilization is asked to make the
//!    puppet**, with the name it is made under and no number yet, and
//!    is given its number once it is made. One with no number is not
//!    a puppet yet, and is listed to nobody. One left so, by a
//!    creation that died with its container, is cleaned up later: see
//!    [`Store::abandoned`].
//! 4. **Its arguments are kept as they were written**, so that they
//!    are answered without asking the civilization for them.

use diverge_sdk::container_proxy::inside::Client;
use puppeteer_agent_library::Mode;
use serde_json::Value;
use sqlx::Row as _;
use sqlx::postgres::PgRow;

use crate::store::{Store, failed};

/// The table. `owner_template` and `owner_index` are the agent the
/// puppet is of: rule 1. `template` and `index` are the puppet's own:
/// rule 2, `index` null until it is made. `arguments` is the JSON its
/// template was made with: rule 4.
pub const STATEMENT: &str = "create table if not exists puppets (
        agent_name text primary key,
        owner_template text not null,
        owner_index bigint not null,
        mode text not null,
        template text not null,
        index bigint,
        extra_memory bigint not null,
        extra_disk bigint not null,
        arguments text not null,
        created timestamptz not null default now()
    )";

/// How long a puppet may be without a number before it is taken for
/// one whose creation died with its container, in seconds. A creation
/// is a handful of requests to the civilization.
const ABANDONED: f64 = 600.0;

/// An agent, as a puppet is its: rule 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// The agent's template, by id.
    pub template: String,
    /// The agent's number among the agents of that template.
    pub index: u64,
}

/// One puppet, as it is kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Puppet {
    /// The name it was made under on the civilization, which no other agent
    /// has. No caller sees it.
    pub agent_name: String,
    /// Eager or lazy.
    pub mode: Mode,
    /// Its template, by id.
    pub template: String,
    /// Its number among the agents of that template, once it is made.
    pub index: Option<u64>,
    /// The memory asked for beyond the image's own, in bytes.
    pub extra_memory: u64,
    /// The disk asked for beyond the image's own, in bytes.
    pub extra_disk: u64,
    /// The arguments its template was made with.
    pub arguments: Value,
    /// When it was made, in seconds since 1970.
    pub created: i64,
}

/// A mode, as the table keeps it and as an answer states it.
pub fn word(mode: Mode) -> &'static str {
    match mode {
        Mode::Eager => "eager",
        Mode::Lazy => "lazy",
    }
}

/// The beginning of every read of a puppet: what it selects.
macro_rules! select {
    () => {
        "select agent_name, mode, template, index, extra_memory, extra_disk, arguments, extract(epoch from created)::bigint as created from puppets"
    };
}

/// A number the database keeps signed, as it is: none is ever
/// negative.
fn unsigned(number: i64) -> u64 {
    u64::try_from(number).unwrap_or(0)
}

/// A number, as the database keeps it.
fn signed(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

/// A row, read.
fn read(row: &PgRow) -> Result<Puppet, sqlx::Error> {
    Ok(Puppet {
        agent_name: row.try_get("agent_name")?,
        mode: if row.try_get::<String, _>("mode")? == word(Mode::Eager) { Mode::Eager } else { Mode::Lazy },
        template: row.try_get("template")?,
        index: row.try_get::<Option<i64>, _>("index")?.map(unsigned),
        extra_memory: unsigned(row.try_get("extra_memory")?),
        extra_disk: unsigned(row.try_get("extra_disk")?),
        arguments: serde_json::from_str(&row.try_get::<String, _>("arguments")?).unwrap_or_default(),
        created: row.try_get("created")?,
    })
}

/// Forget the puppet made under `agent_name`: its queue, see
/// [`queue`](crate::queue), and then the puppet.
pub(crate) async fn forget(pool: &sqlx::PgPool, agent_name: &str) -> Result<(), String> {
    sqlx::query("delete from requests r using puppets p where p.agent_name = $1 and r.template = p.template and r.index = p.index").bind(agent_name).execute(pool).await.map_err(failed)?;
    sqlx::query("delete from puppets where agent_name = $1").bind(agent_name).execute(pool).await.map_err(failed)?;
    Ok(())
}

impl Store {
    /// Keep a puppet of `owner` that is about to be made: rule 3.
    pub async fn begin(&self, client: &Client, owner: &Owner, puppet: &Puppet) -> Result<(), String> {
        sqlx::query("insert into puppets (agent_name, owner_template, owner_index, mode, template, extra_memory, extra_disk, arguments) values ($1, $2, $3, $4, $5, $6, $7, $8)")
            .bind(&puppet.agent_name)
            .bind(&owner.template)
            .bind(signed(owner.index))
            .bind(word(puppet.mode))
            .bind(&puppet.template)
            .bind(signed(puppet.extra_memory))
            .bind(signed(puppet.extra_disk))
            .bind(puppet.arguments.to_string())
            .execute(self.pool(client).await?)
            .await
            .map_err(failed)?;
        Ok(())
    }

    /// The puppet made under `agent_name` is made, and is numbered
    /// `index` among the agents of its template.
    pub async fn created(&self, client: &Client, agent_name: &str, index: u64) -> Result<(), String> {
        sqlx::query("update puppets set index = $2 where agent_name = $1").bind(agent_name).bind(signed(index)).execute(self.pool(client).await?).await.map_err(failed)?;
        Ok(())
    }

    /// The puppet made under `agent_name` is gone from the civilization, or
    /// was never made: forget it, and its queue with it.
    pub async fn forget(&self, client: &Client, agent_name: &str) -> Result<(), String> {
        forget(self.pool(client).await?, agent_name).await
    }

    /// Every puppet of `owner` that is made, or only those of the
    /// template `template`: by template, and by number in each. Rules
    /// 1 and 3.
    pub async fn of(&self, client: &Client, owner: &Owner, template: Option<&str>) -> Result<Vec<Puppet>, String> {
        let rows = sqlx::query(concat!(select!(), " where owner_template = $1 and owner_index = $2 and index is not null and ($3::text is null or template = $3) order by template, index"))
            .bind(&owner.template)
            .bind(signed(owner.index))
            .bind(template)
            .fetch_all(self.pool(client).await?)
            .await
            .map_err(failed)?;
        rows.iter().map(read).collect::<Result<Vec<_>, _>>().map_err(failed)
    }

    /// The puppet numbered `index` of the template `template`, where
    /// `owner` has it.
    pub async fn one(&self, client: &Client, owner: &Owner, template: &str, index: u64) -> Result<Option<Puppet>, String> {
        Ok(self.of(client, owner, Some(template)).await?.into_iter().find(|puppet| puppet.index == Some(index)))
    }

    /// Whether this tool made the agent numbered `index` of the
    /// template `template`, for any agent: whether it is a puppet of
    /// this tool's.
    pub async fn made(&self, client: &Client, template: &str, index: u64) -> Result<bool, String> {
        sqlx::query_scalar("select exists(select 1 from puppets where template = $1 and index = $2)").bind(template).bind(signed(index)).fetch_one(self.pool(client).await?).await.map_err(failed)
    }

    /// Every puppet, of any agent, left without a number for longer
    /// than a creation takes: rule 3.
    pub async fn abandoned(&self, client: &Client) -> Result<Vec<Puppet>, String> {
        let rows = sqlx::query(concat!(select!(), " where index is null and created < now() - make_interval(secs => $1)")).bind(ABANDONED).fetch_all(self.pool(client).await?).await.map_err(failed)?;
        rows.iter().map(read).collect::<Result<Vec<_>, _>>().map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_puppet_is_kept_under_the_name_it_was_made_by() {
        assert!(STATEMENT.contains("agent_name text primary key"));
        assert_eq!((word(Mode::Eager), word(Mode::Lazy)), ("eager", "lazy"));
    }
}
