//! The puppets this tool made, in its database.
//!
//! The daemon keeps the puppets themselves: each is an agent there.
//! What is kept here is whose each one is, and which:
//!
//! 1. **A puppet is an agent's**: the one that made it, by its
//!    template and its number, which the daemon states of every call
//!    and no agent can forge. An agent lists and deletes its own, and
//!    sees no other's.
//! 2. **It is known by its mode and its index.** The index is this
//!    tool's: each agent's eager puppets are numbered from 0 in the
//!    order they were made, and its lazy ones are too. It is not the
//!    number the daemon gives the puppet, which counts the agents of
//!    one template: puppets made with different dependencies or
//!    extras are of different templates, and each of those counts
//!    from 0.
//! 3. **An index is never used again.** One whose puppet is deleted
//!    stays unused, so an index never comes to mean another puppet.
//! 4. **A row is written before the daemon is asked for anything**,
//!    and its `status` says how far that went: `creating`, and then
//!    `created`. So a puppet half made when the container stopped is
//!    still listed, and is deleted as any other is.

use diverge_sdk::container_proxy::inside::Client;
use puppeteer_agent_library::Mode;
use sqlx::Row as _;
use sqlx::postgres::PgRow;

use crate::store::{Store, failed};

/// The tables. `numbers` is the next index of each agent's puppets of
/// each mode: rule 3. In `puppets`, `number` is the puppet's index;
/// `template` and `index` are where the daemon has it, null until the
/// daemon has made that much of it; and `dependencies` is the digests
/// of the images it depends on, beside this tool's, as a JSON array.
pub const STATEMENTS: [&str; 2] = [
    "create table if not exists numbers (
        agent_template text not null,
        agent_index bigint not null,
        mode text not null,
        next bigint not null,
        primary key (agent_template, agent_index, mode)
    )",
    "create table if not exists puppets (
        agent_template text not null,
        agent_index bigint not null,
        mode text not null,
        number bigint not null,
        agent_name text not null,
        template text,
        index bigint,
        extra_memory bigint not null,
        extra_disk bigint not null,
        dependencies text not null,
        status text not null,
        created timestamptz not null default now(),
        primary key (agent_template, agent_index, mode, number)
    )",
];

/// A puppet being made: the daemon has been asked, or is about to be.
pub const CREATING: &str = "creating";

/// A puppet made.
pub const CREATED: &str = "created";

/// An agent, as a puppet is its: rule 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// The agent's template, by id.
    pub template: String,
    /// The agent's number among the agents of that template.
    pub index: u64,
}

/// Which puppet: the one of that mode and that index, of that agent.
#[derive(Debug, Clone, Copy)]
pub struct Which<'a> {
    /// Whose it is.
    pub owner: &'a Owner,
    /// Eager or lazy.
    pub mode: Mode,
    /// Its index: rule 2.
    pub number: u64,
}

/// One puppet, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Puppet {
    /// Eager or lazy.
    pub mode: Mode,
    /// Its index: rule 2.
    pub number: u64,
    /// The name it has on the daemon, which no other agent has.
    pub agent_name: String,
    /// Its template on the daemon, by id, once that is made.
    pub template: Option<String>,
    /// Its number among the agents of that template, once it is made.
    pub index: Option<u64>,
    /// The memory asked for beyond the image's own, in bytes.
    pub extra_memory: u64,
    /// The disk asked for beyond the image's own, in bytes.
    pub extra_disk: u64,
    /// The digests of the images it depends on, beside this tool's.
    pub dependencies: Vec<String>,
    /// How far it has come: rule 4.
    pub status: String,
    /// When it was made, in seconds since 1970.
    pub created: i64,
}

impl Puppet {
    /// Where the daemon has it: its template and its number there,
    /// once it is made.
    pub fn placed(&self) -> Option<(&str, u64)> {
        Some((self.template.as_deref()?, self.index?))
    }
}

/// A mode, as the table keeps it and as an answer states it.
pub fn word(mode: Mode) -> &'static str {
    match mode {
        Mode::Eager => "eager",
        Mode::Lazy => "lazy",
    }
}

/// The end of every change to one puppet: which one, by the first
/// four parameters.
macro_rules! named {
    () => {
        " where agent_template = $1 and agent_index = $2 and mode = $3 and number = $4"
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
        mode: if row.try_get::<String, _>("mode")? == word(Mode::Eager) { Mode::Eager } else { Mode::Lazy },
        number: unsigned(row.try_get("number")?),
        agent_name: row.try_get("agent_name")?,
        template: row.try_get("template")?,
        index: row.try_get::<Option<i64>, _>("index")?.map(unsigned),
        extra_memory: unsigned(row.try_get("extra_memory")?),
        extra_disk: unsigned(row.try_get("extra_disk")?),
        dependencies: serde_json::from_str(&row.try_get::<String, _>("dependencies")?).unwrap_or_default(),
        status: row.try_get("status")?,
        created: row.try_get("created")?,
    })
}

impl Store {
    /// Keep a puppet of `owner` that is about to be made, and answer
    /// the index it is given: rules 2 to 4. Its name on the daemon is
    /// `agent_name` of that index. The index is taken and the puppet
    /// kept together, or neither.
    pub async fn begin(&self, client: &Client, owner: &Owner, puppet: &Puppet, agent_name: impl Fn(u64) -> String) -> Result<(u64, String), String> {
        let mut together = self.pool(client).await?.begin().await.map_err(failed)?;
        let taken: i64 = sqlx::query_scalar(
            "insert into numbers (agent_template, agent_index, mode, next) values ($1, $2, $3, 1)
            on conflict (agent_template, agent_index, mode) do update set next = numbers.next + 1
            returning next - 1",
        )
        .bind(&owner.template)
        .bind(signed(owner.index))
        .bind(word(puppet.mode))
        .fetch_one(&mut *together)
        .await
        .map_err(failed)?;
        let number = unsigned(taken);
        let named = agent_name(number);
        sqlx::query("insert into puppets (agent_template, agent_index, mode, number, agent_name, extra_memory, extra_disk, dependencies, status) values ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
            .bind(&owner.template)
            .bind(signed(owner.index))
            .bind(word(puppet.mode))
            .bind(taken)
            .bind(&named)
            .bind(signed(puppet.extra_memory))
            .bind(signed(puppet.extra_disk))
            .bind(serde_json::to_string(&puppet.dependencies).unwrap_or_else(|_| "[]".to_string()))
            .bind(CREATING)
            .execute(&mut *together)
            .await
            .map_err(failed)?;
        together.commit().await.map_err(failed)?;
        Ok((number, named))
    }

    /// The puppet is made: where the daemon has it, and its creation
    /// done.
    pub async fn created(&self, client: &Client, which: Which<'_>, template: &str, index: u64) -> Result<(), String> {
        sqlx::query(concat!("update puppets set template = $5, index = $6, status = $7", named!()))
            .bind(&which.owner.template)
            .bind(signed(which.owner.index))
            .bind(word(which.mode))
            .bind(signed(which.number))
            .bind(template)
            .bind(signed(index))
            .bind(CREATED)
            .execute(self.pool(client).await?)
            .await
            .map_err(failed)?;
        Ok(())
    }

    /// The puppet is gone from the daemon: forget it. Its index stays
    /// unused: rule 3.
    pub async fn forget(&self, client: &Client, which: Which<'_>) -> Result<(), String> {
        sqlx::query(concat!("delete from puppets", named!())).bind(&which.owner.template).bind(signed(which.owner.index)).bind(word(which.mode)).bind(signed(which.number)).execute(self.pool(client).await?).await.map_err(failed)?;
        Ok(())
    }

    /// Every puppet of `owner`, or only those of `mode`: the eager
    /// ones first, each mode's by index. Rule 1.
    pub async fn of(&self, client: &Client, owner: &Owner, mode: Option<Mode>) -> Result<Vec<Puppet>, String> {
        let rows = sqlx::query("select mode, number, agent_name, template, index, extra_memory, extra_disk, dependencies, status, extract(epoch from created)::bigint as created from puppets where agent_template = $1 and agent_index = $2 and ($3::text is null or mode = $3) order by mode, number")
            .bind(&owner.template)
            .bind(signed(owner.index))
            .bind(mode.map(word))
            .fetch_all(self.pool(client).await?)
            .await
            .map_err(failed)?;
        rows.iter().map(read).collect::<Result<Vec<_>, _>>().map_err(failed)
    }

    /// The puppet `which`, where its agent has it.
    pub async fn one(&self, client: &Client, which: Which<'_>) -> Result<Option<Puppet>, String> {
        Ok(self.of(client, which.owner, Some(which.mode)).await?.into_iter().find(|puppet| puppet.number == which.number))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_puppet_is_kept_by_its_agent_its_mode_and_its_index() {
        assert!(STATEMENTS[1].contains("primary key (agent_template, agent_index, mode, number)"));
        // The eager ones sort first, as they are listed.
        assert!(word(Mode::Eager) < word(Mode::Lazy));
    }
}
