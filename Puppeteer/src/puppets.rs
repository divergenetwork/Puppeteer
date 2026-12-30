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
//!    says it is made once it is whole. One that is not is listed to
//!    nobody. One left so, by a creation that died with its container,
//!    is cleaned up later: see [`Store::unfinished`].
//! 4. **A puppet is known before its making is answered.** An eager one
//!    may open its stream before this tool has read its number. Its name
//!    says which it is, since nobody else has it, and its number is kept
//!    then: see [`Store::knows`].

use diverge_sdk::container_proxy::inside::Client;
use puppeteer_agent_library::Mode;
use sqlx::Row as _;
use sqlx::postgres::PgRow;

use crate::store::{Store, failed};

/// The table. `owner_template` and `owner_index` are the agent the
/// puppet is of: rule 1. `template` and `index` are the puppet's own:
/// rule 2, `index` null until it is known: rule 4. `made` is whether it
/// is whole: rule 3.
pub const STATEMENT: &str = "create table if not exists puppets (
        agent_name text primary key,
        owner_template text not null,
        owner_index bigint not null,
        mode text not null,
        template text not null,
        index bigint,
        extra_memory bigint not null,
        extra_disk bigint not null,
        made boolean not null default false,
        created timestamptz not null default now()
    )";

/// An agent, as a puppet is its: rule 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// The agent's template, by id.
    pub template: String,
    /// The agent's number among the agents of that template.
    pub index: u64,
}

/// In the words an authorizer reads, after "the agent".
impl std::fmt::Display for Owner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} of the template {}", self.index, self.template)
    }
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
        "select agent_name, mode, template, index, extra_memory, extra_disk, extract(epoch from created)::bigint as created from puppets"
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
        sqlx::query("insert into puppets (agent_name, owner_template, owner_index, mode, template, extra_memory, extra_disk) values ($1, $2, $3, $4, $5, $6, $7)")
            .bind(&puppet.agent_name)
            .bind(&owner.template)
            .bind(signed(owner.index))
            .bind(word(puppet.mode))
            .bind(&puppet.template)
            .bind(signed(puppet.extra_memory))
            .bind(signed(puppet.extra_disk))
            .execute(self.pool(client).await?)
            .await
            .map_err(failed)?;
        Ok(())
    }

    /// The puppet made under `agent_name` is whole, and is numbered
    /// `index` among the agents of its template.
    pub async fn created(&self, client: &Client, agent_name: &str, index: u64) -> Result<(), String> {
        sqlx::query("update puppets set index = $2, made = true where agent_name = $1").bind(agent_name).bind(signed(index)).execute(self.pool(client).await?).await.map_err(failed)?;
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
        let rows = sqlx::query(concat!(select!(), " where owner_template = $1 and owner_index = $2 and made and ($3::text is null or template = $3) order by template, index"))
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

    /// Whether the agent numbered `index` of the template `template`,
    /// and named `name`, is a puppet of this tool's, made for any agent or
    /// being made: rule 4. One whose number was not known has it kept.
    pub async fn knows(&self, client: &Client, template: &str, index: u64, name: Option<&str>) -> Result<bool, String> {
        knows(self.pool(client).await?, template, index, name).await
    }

    /// Every puppet that is not whole, of any agent, with whose it is:
    /// rule 3.
    pub async fn unfinished(&self, client: &Client) -> Result<Vec<(Owner, String)>, String> {
        let rows = sqlx::query("select owner_template, owner_index, agent_name from puppets where not made").fetch_all(self.pool(client).await?).await.map_err(failed)?;
        rows.iter().map(|row| Ok((Owner { template: row.try_get("owner_template")?, index: unsigned(row.try_get("owner_index")?) }, row.try_get("agent_name")?))).collect::<Result<_, sqlx::Error>>().map_err(failed)
    }
}

/// [`Store::knows`]. One statement, so that two that ask at once of a
/// puppet whose number is not kept are both answered.
async fn knows(pool: &sqlx::PgPool, template: &str, index: u64, name: Option<&str>) -> Result<bool, String> {
    let known = sqlx::query("update puppets set index = $2 where template = $1 and (index = $2 or (index is null and agent_name = $3))").bind(template).bind(signed(index)).bind(name).execute(pool).await.map_err(failed)?;
    Ok(known.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_puppet_is_kept_under_the_name_it_was_made_by() {
        assert!(STATEMENT.contains("agent_name text primary key"));
        assert_eq!((word(Mode::Eager), word(Mode::Lazy)), ("eager", "lazy"));
    }

    /// Who is known as a puppet, against a real database: run with
    /// `PUPPETEER_TEST_POSTGRES` set, as the queue's test is. It makes its
    /// table where no other test looks.
    #[test]
    fn a_puppet_is_known_by_its_number_and_before_that_by_its_name() {
        let Ok(url) = std::env::var("PUPPETEER_TEST_POSTGRES") else { return };
        tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime").block_on(async {
            let pool = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect(&url).await.expect("the database");
            sqlx::query(sqlx::AssertSqlSafe(STATEMENT.replace("table if not exists", "temporary table"))).execute(&pool).await.expect("a table");
            for name in ["one", "two"] {
                sqlx::query("insert into puppets (agent_name, owner_template, owner_index, mode, template, extra_memory, extra_disk) values ($1, 'o', 4, 'eager', 't', 0, 0)").bind(name).execute(&pool).await.expect("a puppet");
            }
            // Before its number is kept, it is known by its name alone, and only of its template.
            assert_eq!(knows(&pool, "t", 7, None).await, Ok(false));
            assert_eq!(knows(&pool, "t", 7, Some("other")).await, Ok(false));
            assert_eq!(knows(&pool, "u", 7, Some("one")).await, Ok(false));
            assert_eq!(knows(&pool, "t", 7, Some("one")).await, Ok(true));
            // Then by its number, whatever it is named, and by no other number.
            assert_eq!(knows(&pool, "t", 7, None).await, Ok(true));
            assert_eq!(knows(&pool, "t", 8, Some("one")).await, Ok(false));
            assert_eq!(knows(&pool, "u", 7, None).await, Ok(false));
            // The other is untouched, and neither is whole.
            let left: Vec<(String, Option<i64>)> = sqlx::query_as("select agent_name, index from puppets where not made order by agent_name").fetch_all(&pool).await.expect("rows");
            assert_eq!(left, [("one".to_string(), Some(7)), ("two".to_string(), None)]);
        });
    }
}
