//! Every scenario on a real MySQL server. Ignored by default:
//!
//! ```sh
//! HAS_MANY_DEEP_TEST_MYSQL_URL=mysql://root:secret@127.0.0.1/has_many_deep \
//!   cargo test --features database-mysql --test mysql -- --ignored --test-threads=1
//! ```
//!
//! Each test wipes the URL's database and seeds the PHP package's rows.

#![cfg(feature = "database-mysql")]
#![allow(missing_docs)]

mod common;

use common::*;
use laravel::Application;

fn mysql() -> Application {
    let url = std::env::var("HAS_MANY_DEEP_TEST_MYSQL_URL")
        .expect("set HAS_MANY_DEEP_TEST_MYSQL_URL to run the MySQL tests");
    app("mysql", &url)
}

scenario_tests!(
    #[ignore = "needs HAS_MANY_DEEP_TEST_MYSQL_URL"]
    app = mysql
);
