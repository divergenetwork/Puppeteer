//! The tool's database: the pool, and the table made.
//!
//! The proxy beside the program serves it Postgres in three scopes.
//! The tool is one container for every agent that declares its
//! template, and runs for no one agent, so what it keeps is in
//! `Template`: the database of that one tool. What is kept there is in
//! [`puppets`](crate::puppets) and in [`queue`](crate::queue).

use diverge_sdk::container_proxy::inside::{Client, Scope};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::OnceCell;

/// Every statement that makes the tables, in order; each `if not
/// exists`, so ensuring it again changes nothing.
const STATEMENTS: [&str; 3] = [crate::puppets::STATEMENT, crate::queue::REQUESTS, crate::queue::OWNERS];

/// How many connections the pool has at most.
const CONNECTIONS: u32 = 8;

/// How many times the tables are ensured before giving up. Two
/// programs that make the same table at the same instant can have one
/// of them refused, though each said `if not exists`; asked again, it
/// finds the table there.
const ENSURED: usize = 3;

/// A failure of the database, said.
pub fn failed(error: sqlx::Error) -> String {
    format!("the tool's database could not be reached: {error}")
}

/// The pool, made and the tables ensured on first use. A failure
/// leaves nothing behind, so the next use tries again.
#[derive(Default)]
pub struct Store {
    pool: OnceCell<PgPool>,
}

impl Store {
    /// The pool, through the proxy's loopback pgwire.
    pub(crate) async fn pool(&self, client: &Client) -> Result<&PgPool, String> {
        self.pool
            .get_or_try_init(|| async {
                let pool = PgPoolOptions::new().max_connections(CONNECTIONS).connect(&client.postgres_url(Scope::Template)).await?;
                let mut attempt = 1;
                loop {
                    let ensured = async {
                        for statement in STATEMENTS {
                            sqlx::query(statement).execute(&pool).await?;
                        }
                        Ok::<_, sqlx::Error>(())
                    };
                    match ensured.await {
                        Ok(()) => break,
                        Err(error) if attempt == ENSURED => return Err(error),
                        Err(_) => attempt += 1,
                    }
                }
                Ok(pool)
            })
            .await
            .map_err(failed)
    }
}
