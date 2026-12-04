# Conventions for laravel-has-many-deep

This crate is a package for [laravel-rust](https://docs.rs/laravel-rust), a port of
[`staudenmeir/eloquent-has-many-deep`](https://github.com/staudenmeir/eloquent-has-many-deep). It
follows the conventions of Spatie's laravel-rust packages (`spatie-laravel-query-builder`,
`spatie-laravel-permission`) and of the framework itself. Review every change against these rules.

## Rust API

1. Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/).
2. Every public type implements `Debug` (the `missing_debug_implementations` lint enforces it).
3. Every public item has documentation (`missing_docs`). A public function whose result fails documents
   its failures in an `# Errors` section (`clippy::missing_errors_doc`, part of `clippy::pedantic`).
4. Expected failures return `laravel::Error`, never panic. The one exception is a relation whose keys
   don't fit its tables, met by a method that returns a query condition or expression (`exists`,
   `count`): it panics with the reason and documents it under `# Panics`, as laravel-rust's own
   relation conditions do for a broken definition.
5. No `unsafe` (`unsafe_code = "forbid"`).

## laravel-rust

6. Depend on `laravel-rust` with a caret requirement (`version = "0.2"`), never an exact pin (`=0.2.x`):
   an exact pin cannot be combined with applications on a newer patch.
7. Use the framework's public facade (`laravel::…`), never `laravel-rust-database` directly and never a
   `#[doc(hidden)]` item (`__name`, `AnyRelation`, `Definition`, `JoinRow::__from_row`, ...). Where the
   public API stops (no generic model query, closed relations), the crate takes the model's query
   function and offers its own methods, and the README's list of what laravel-rust leaves out says so.
8. Reuse what the framework owns: a lazy relation query is a plain `Builder<R>` (so pagination, eager
   loads, scopes and connections are the framework's), and intermediate models are read with the
   model's own query. Only the eager load, which needs the parent's key beside each row, reads rows
   itself, through the public `FromRow`.

## Behaviour

9. Behaviour follows the PHP package unless the README's comparison table says otherwise: the same
   default keys (laravel-rust's `{model}_id` and key column), the same joins from the related end,
   the same `laravel_through_key` matching, the same soft-delete and `withTrashed` rules.
10. A relation that the conventions or the given keys can't build fails its queries with an error that
    names the tables, never with wrong SQL.

## Tests and docs

11. A bug fix comes with a regression test. Integration tests run a real laravel-rust application
    (`tests/common`) with the PHP package's fixture, one function per scenario in
    `tests/common/scenarios.rs`, on in-memory SQLite (`tests/sqlite.rs`) and, ignored unless a server
    URL is given, on PostgreSQL and MySQL (`tests/postgres.rs`, `tests/mysql.rs`). A new scenario is
    added to the `scenario_tests!` list so that every database runs it.
12. A change to the public API updates the README examples and the comparison table with the PHP
    package.
13. `Cargo.lock` stays committed, including for this library, so CI and advisory checks are reproducible.
14. Nothing is pushed or published without the maintainer's say-so.
15. `scripts/check` must pass: formatting, clippy with `-D warnings`, tests, doctests, docs with
    `-D warnings`, and `cargo publish --dry-run`.
