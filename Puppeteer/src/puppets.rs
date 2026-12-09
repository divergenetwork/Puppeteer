//! The puppets this tool made, in its database.
//!
//! The daemon keeps the puppets themselves: each is an agent there.
//! What is kept here is whose each one is:
//!
//! 1. **A puppet is an agent's**: the one that made it, by its
//!    template and its number, which the daemon states of every call
//!    and no agent can forge. An agent lists and deletes its own, and
//!    sees no other's.
//! 2. **It has the name its agent gave it**, which is that agent's
//!    alone: two agents may each have one named the same. The name is
//!    taken until the puppet is deleted from the daemon, and not
//!    before.
//! 3. **A row is written before the daemon is asked for anything**,
//!    and its `status` says how far that went: `creating`, and then
//!    `created`. So a puppet half made when the container stopped is
//!    still listed, and is deleted as any other is.

use diverge_sdk::container_proxy::inside::Client;
use puppeteer_agent_library::Mode;
use sqlx::Row as _;
use sqlx::postgres::PgRow;

use crate::store::{Store, failed};

/// The table: rule 3. `template` and `index` are null until the
/// daemon has made that much of the puppet. `dependencies` is the
/// digests of the images the puppet depends on, beside this tool's,
/// as a JSON array.
pub const STATEMENT: &str = "create table if not exists puppets (
        agent_template text not null,
        agent_index bigint not null,
        name text not null,
        mode text not null,
        agent_name text not null,
        template text,
        index bigint,
        extra_memory bigint not null,
        extra_disk bigint not null,
        dependencies text not null,
        status text not null,
        created timestamptz not null default now(),
        primary key (agent_template, agent_index, name)
    )";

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

/// Which puppet: the one of that name, of that agent.
#[derive(Debug, Clone, Copy)]
pub struct Which<'a> {
    /// Whose it is.
    pub owner: &'a Owner,
    /// The name its agent gave it.
    pub name: &'a str,
}

/// One puppet, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Puppet {
    /// The name its agent gave it.
    pub name: String,
    /// Eager or lazy.
    pub mode: Mode,
    /// The name it has on the daemon, which no other agent has.
    pub agent_name: String,
    /// Its template, by id, once that is made.
    pub template: Option<String>,
    /// Its number among the agents of that template, once it is made.
    pub index: Option<u64>,
    /// The memory asked for beyond the image's own, in bytes.
    pub extra_memory: u64,
    /// The disk asked for beyond the image's own, in bytes.
    pub extra_disk: u64,
    /// The digests of the images it depends on, beside this tool's.
    pub dependencies: Vec<String>,
    /// How far it has come: rule 3.
    pub status: String,
    /// When it was made, in seconds since 1970.
    pub created: i64,
}

impl Puppet {
    /// Its template and its number, where the daemon has made it.
    pub fn placed(&self) -> Option<(&str, u64)> {
        Some((self.template.as_deref()?, self.index?))
    }
}

/// A mode, as the table keeps it.
pub fn word(mode: Mode) -> &'static str {
    match mode {
        Mode::Eager => "eager",
        Mode::Lazy => "lazy",
    }
}

/// The end of every change to one puppet: which one, by the first
/// three parameters.
macro_rules! named {
    () => {
        " where agent_template = $1 and agent_index = $2 and name = $3"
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
        name: row.try_get("name")?,
        mode: if row.try_get::<String, _>("mode")? == word(Mode::Eager) { Mode::Eager } else { Mode::Lazy },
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
    /// Keep a puppet that is about to be made: rule 3. `false` where
    /// its agent has one of that name already, and nothing is kept.
    pub async fn begin(&self, client: &Client, which: Which<'_>, puppet: &Puppet) -> Result<bool, String> {
        let kept = sqlx::query("insert into puppets (agent_template, agent_index, name, mode, agent_name, extra_memory, extra_disk, dependencies, status) values ($1, $2, $3, $4, $5, $6, $7, $8, $9) on conflict do nothing")
            .bind(&which.owner.template)
            .bind(signed(which.owner.index))
            .bind(which.name)
            .bind(word(puppet.mode))
            .bind(&puppet.agent_name)
            .bind(signed(puppet.extra_memory))
            .bind(signed(puppet.extra_disk))
            .bind(serde_json::to_string(&puppet.dependencies).unwrap_or_else(|_| "[]".to_string()))
            .bind(CREATING)
            .execute(self.pool(client).await?)
            .await
            .map_err(failed)?;
        Ok(kept.rows_affected() > 0)
    }

    /// The puppet is made: its template, its number, and its creation
    /// done.
    pub async fn created(&self, client: &Client, which: Which<'_>, template: &str, index: u64) -> Result<(), String> {
        sqlx::query(concat!("update puppets set template = $4, index = $5, status = $6", named!()))
            .bind(&which.owner.template)
            .bind(signed(which.owner.index))
            .bind(which.name)
            .bind(template)
            .bind(signed(index))
            .bind(CREATED)
            .execute(self.pool(client).await?)
            .await
            .map_err(failed)?;
        Ok(())
    }

    /// The puppet is gone from the daemon: forget it, and free its
    /// name.
    pub async fn forget(&self, client: &Client, which: Which<'_>) -> Result<(), String> {
        sqlx::query(concat!("delete from puppets", named!())).bind(&which.owner.template).bind(signed(which.owner.index)).bind(which.name).execute(self.pool(client).await?).await.map_err(failed)?;
        Ok(())
    }

    /// Every puppet of `owner`, sorted by name: rule 1.
    pub async fn of(&self, client: &Client, owner: &Owner) -> Result<Vec<Puppet>, String> {
        let rows = sqlx::query("select name, mode, agent_name, template, index, extra_memory, extra_disk, dependencies, status, extract(epoch from created)::bigint as created from puppets where agent_template = $1 and agent_index = $2")
            .bind(&owner.template)
            .bind(signed(owner.index))
            .fetch_all(self.pool(client).await?)
            .await
            .map_err(failed)?;
        let mut puppets = rows.iter().map(read).collect::<Result<Vec<_>, _>>().map_err(failed)?;
        puppets.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(puppets)
    }

    /// The puppet `name` of `owner`, where it has one.
    pub async fn one(&self, client: &Client, which: Which<'_>) -> Result<Option<Puppet>, String> {
        Ok(self.of(client, which.owner).await?.into_iter().find(|puppet| puppet.name == which.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_puppet_is_kept_by_its_agent_and_its_name() {
        assert!(STATEMENT.contains("primary key (agent_template, agent_index, name)"));
    }
}
