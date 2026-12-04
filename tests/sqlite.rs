//! Every scenario on an in-memory SQLite database.

#![allow(missing_docs)]

mod common;

use common::*;

scenario_tests!(app = sqlite);
