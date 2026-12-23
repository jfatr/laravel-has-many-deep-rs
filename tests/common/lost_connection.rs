//! laravel-rust 0.5 repeats a query once when its connection drops. This drops it at the worst
//! moment, when the server has run the statement and its reply is lost, in each of the two queries
//! of a deep load. SQLite has no connection to lose.
//!
//! The application doesn't use `refresh_database`: it runs each test in a transaction, where the
//! framework repeats nothing.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::db::{self, Values};
use laravel::model::model;
use laravel_has_many_deep::{HasManyDeep, Through};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[model(connection = "proxied")]
pub struct Depot {
    pub id: i64,
}

#[model(connection = "proxied")]
pub struct Pallet {
    pub id: i64,
    pub depot_id: i64,
}

#[model(connection = "proxied")]
pub struct Parcel {
    pub id: i64,
    pub pallet_id: i64,
}

fn parcels() -> HasManyDeep<Depot, Parcel> {
    HasManyDeep::new(Parcel::query, [Through::model::<Pallet>()])
        .order_by(Parcel::id.asc())
        .with_intermediate(Pallet::query)
}

pub fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .create()
}

/// A proxy in front of the database server that can lose a reply.
#[derive(Clone, Default)]
struct Proxy(Arc<Mutex<Fault>>);

#[derive(Default)]
struct Fault {
    /// A part of the statement whose reply is lost, until it's prepared.
    statement: Option<&'static str>,
    lost: usize,
}

impl Proxy {
    fn fault(&self) -> MutexGuard<'_, Fault> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lose the reply to the next execution of a statement that contains `statement`.
    fn lose_reply_to(&self, statement: &'static str) -> laravel::Result<()> {
        // A new connection has no prepared statements, so the statement's text goes by again.
        db::connection("proxied")?.disconnect();
        *self.fault() = Fault {
            statement: Some(statement),
            lost: 0,
        };
        Ok(())
    }

    /// Whether `sent` prepares the statement to fail. That disarms the fault, so the statement's
    /// second run, on a new connection, goes through.
    fn prepares(&self, sent: &[u8]) -> bool {
        let mut fault = self.fault();
        let found = fault.statement.is_some_and(|statement| {
            sent.windows(statement.len())
                .any(|window| window == statement.as_bytes())
        });
        if found {
            fault.statement = None;
        }
        found
    }

    async fn serve(self, mut client: TcpStream, server: String) -> std::io::Result<()> {
        let mut server = TcpStream::connect(server).await?;
        let (mut from_client, mut from_server) = (vec![0; 65536], vec![0; 65536]);
        // Both drivers prepare a statement in one round trip and execute it in the next.
        let mut prepared = false;
        loop {
            tokio::select! {
                read = client.read(&mut from_client) => {
                    let sent = &from_client[..read?];
                    if sent.is_empty() {
                        return Ok(());
                    }
                    server.write_all(sent).await?;
                    if prepared {
                        // The server replies once it has run the statement.
                        if server.read(&mut from_server).await? > 0 {
                            self.fault().lost += 1;
                        }
                        return Ok(());
                    }
                    prepared = self.prepares(sent);
                }
                read = server.read(&mut from_server) => {
                    let replied = &from_server[..read?];
                    if replied.is_empty() {
                        return Ok(());
                    }
                    client.write_all(replied).await?;
                }
            }
        }
    }
}

/// `url` pointed at `port` on this machine without TLS, which would hide the statements from the
/// proxy, and the server it named.
fn through(url: &str, port: u16) -> (String, String) {
    let (default_port, plain) = if url.starts_with("mysql") {
        (":3306", "ssl-mode=disabled")
    } else {
        (":5432", "sslmode=disable")
    };
    let start = url.find("://").expect("a URL") + 3;
    let end = url[start..].find('/').map_or(url.len(), |at| start + at);
    let host = url[start..end]
        .rfind('@')
        .map_or(start, |at| start + at + 1);
    let mut server = url[host..end].to_owned();
    if !server.contains(':') {
        server.push_str(default_port);
    }
    let path = url[end..].split('?').next().unwrap_or_default();
    (
        format!("{}127.0.0.1:{port}{path}?{plain}", &url[..host]),
        server,
    )
}

/// The `proxied` connection to the server at `url`, with two depots of two parcels each.
async fn proxied(url: &str) -> laravel::Result<Proxy> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let (url, server) = through(url, listener.local_addr()?.port());
    let proxy = Proxy::default();
    let serving = proxy.clone();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(serving.clone().serve(client, server.clone()));
        }
    });

    db::manager().add_connection("proxied", ConnectionConfig::new(url));
    let connection = db::connection("proxied")?;
    for sql in [
        "drop table if exists depots, pallets, parcels",
        "create table depots (id bigint primary key)",
        "create table pallets (id bigint primary key, depot_id bigint not null)",
        "create table parcels (id bigint primary key, pallet_id bigint not null)",
    ] {
        connection.query(sql).unprepared().await?;
    }
    let row = |id: i64| Values::new().set("id", id);
    connection.table("depots").insert([row(1), row(2)]).await?;
    connection
        .table("pallets")
        .insert([row(11).set("depot_id", 1), row(12).set("depot_id", 2)])
        .await?;
    connection
        .table("parcels")
        .insert([
            row(21).set("pallet_id", 11),
            row(22).set("pallet_id", 11),
            row(23).set("pallet_id", 12),
            row(24).set("pallet_id", 12),
        ])
        .await?;
    Ok(proxy)
}

/// A deep load whose connection drops in either of its queries returns each row once, with its
/// intermediate model, and in a transaction it fails instead.
pub async fn deep_load(url: &str) -> laravel::Result<()> {
    let proxy = proxied(url).await?;
    let depots = Depot::query().order_by(Depot::id).get().await?;
    // The related rows' query, then the intermediate models'.
    for statement in ["laravel_through_key", "in (select "] {
        proxy.lose_reply_to(statement)?;
        let loaded = parcels().load_deep(&depots).await?;
        assert_eq!(proxy.fault().lost, 1, "`{statement}` ran twice");
        let rows: Vec<Vec<(i64, Option<i64>)>> = loaded
            .iter()
            .map(|parcels| {
                parcels
                    .iter()
                    .map(|parcel| {
                        let pallet = parcel.intermediate::<Pallet>("pallet");
                        (parcel.id, pallet.map(|pallet| pallet.id))
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            rows,
            [
                [(21, Some(11)), (22, Some(11))],
                [(23, Some(12)), (24, Some(12))]
            ],
            "`{statement}`"
        );
    }

    proxy.lose_reply_to("laravel_through_key")?;
    let in_transaction = db::connection("proxied")?
        .transaction(async |_| parcels().load(&depots).await)
        .await;
    assert_eq!(proxy.fault().lost, 1);
    assert!(in_transaction.is_err(), "repeated in a transaction");

    db::connection("proxied")?
        .query("drop table depots, pallets, parcels")
        .unprepared()
        .await?;
    Ok(())
}
