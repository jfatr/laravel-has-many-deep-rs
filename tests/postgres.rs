//! Every scenario on a real PostgreSQL server. Ignored by default:
//!
//! ```sh
//! HAS_MANY_DEEP_TEST_POSTGRES_URL=postgres://postgres:secret@127.0.0.1/has_many_deep \
//!   cargo test --features database-postgres --test postgres -- --ignored --test-threads=1
//! ```
//!
//! Each test wipes the URL's database and seeds the PHP package's rows.

#![cfg(feature = "database-postgres")]
#![allow(missing_docs)]

mod common;

use common::*;
use laravel::Application;

fn url() -> String {
    std::env::var("HAS_MANY_DEEP_TEST_POSTGRES_URL")
        .expect("set HAS_MANY_DEEP_TEST_POSTGRES_URL to run the PostgreSQL tests")
}

fn postgres() -> Application {
    app("postgres", &url())
}

scenario_tests!(
    #[ignore = "needs HAS_MANY_DEEP_TEST_POSTGRES_URL"]
    app = postgres
);

#[laravel::test(app = common::lost_connection::app)]
#[ignore = "needs HAS_MANY_DEEP_TEST_POSTGRES_URL"]
async fn deep_load_survives_a_lost_connection() -> laravel::Result<()> {
    common::lost_connection::deep_load(&url()).await
}
