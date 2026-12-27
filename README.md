# laravel-has-many-deep

Relations across any number of intermediate tables for [laravel-rust](https://docs.rs/laravel-rust)
models, ported from
[`staudenmeir/eloquent-has-many-deep`](https://github.com/staudenmeir/eloquent-has-many-deep).

laravel-rust's `#[has_many_through]` crosses one intermediate model. A `HasManyDeep` relation
crosses as many as it needs, and each hop may be a has-many, a belongs-to, a many-to-many pivot
table or a polymorphic relation: country → users → posts → comments, user → `role_user` → roles →
permissions, tag → `taggables` → posts → comments.

```toml
[dependencies]
laravel = { package = "laravel-rust", version = "0.7", features = ["database-sqlite"] }
laravel-has-many-deep-rs = "0.5"
```

For Laravel Rust 0.5 applications, keep `laravel-has-many-deep-rs` on the 0.4.x series.

Requires Rust 1.99 and laravel-rust 0.7. An application still on laravel-rust 0.4 stays on
`laravel-has-many-deep-rs = "0.3"`, and one on laravel-rust 0.3 on `"0.2"`. The dependency on
laravel-rust is a caret requirement, so it combines with any 0.7.x application, and the crate only
uses laravel-rust's public API (no `#[doc(hidden)]` item, no `laravel-rust-database` internals).
The crate's `database-sqlite` (default), `database-postgres` and `database-mysql` features only
matter when it is built on its own; an application already picks its driver on its own `laravel`
dependency.

## Example

```rust,ignore
use laravel::model::model;
use laravel_has_many_deep::{HasManyDeep, HasOneDeep, Through};

#[model]
pub struct Country { pub id: i64 }

#[model]
pub struct User { pub id: i64, pub country_id: i64 }

#[model]
pub struct Post { pub id: i64, pub user_id: i64 }

#[model]
pub struct Comment { pub id: i64, pub post_id: i64 }

impl Country {
    // PHP: $this->hasManyDeep(Comment::class, [User::class, Post::class]);
    pub fn comments() -> HasManyDeep<Country, Comment> {
        HasManyDeep::new(Comment::query, [Through::model::<User>(), Through::model::<Post>()])
    }

    // PHP: $this->hasOneDeep(Comment::class, [User::class, Post::class]);
    pub fn latest_comment() -> HasOneDeep<Country, Comment> {
        Country::comments().order_by(Comment::id.desc()).one()
    }
}

async fn show(country: &Country) -> laravel::Result<()> {
    // $country->comments
    let comments = Country::comments().get(country).await?;

    // $country->comments()->where(...)->paginate(15): a plain model query
    let page = Country::comments()
        .query(country)?
        .filter(Comment::id.gt(100))
        .paginate(15)
        .await?;

    // Country::with('comments')->get(): one query for all the countries
    let countries = Country::all().await?;
    let per_country: Vec<Vec<Comment>> = Country::comments().load(&countries).await?;

    // Keep every country, even when no comment matches.
    let matching = Country::comments().load_where(&countries, Comment::id.gt(100)).await?;
    let latest = Country::latest_comment().load_where(&countries, Comment::id.gt(100)).await?;

    // Country::has('comments') / whereHas / withCount
    let active = Country::query().filter(Country::comments().exists()).get().await?;
    let busy = Country::query().filter(Country::comments().count().ge(10)).get().await?;
    Ok(())
}
```

The related model's query function (`Comment::query`) stands where PHP names the related class:
laravel-rust has no public way to start a query of a model type from generic code, so the
relation takes the function `#[model]` generates.

### Keys

The keys follow laravel-rust's conventions: hop `i` links the local key of table `i` (the far
parent is table 0) to the foreign key of table `i + 1` (the related model is last). A model's
foreign key is `{snake_case(Model)}_id` and its local key is its key column. A pivot table
(`Through::table("role_user")`) has no model, so its keys come from the next model, as in PHP.

Set keys by position with `foreign_keys` and `local_keys`; `Key::Default` or `None` keeps the
convention, like `null` in PHP:

```rust,ignore
use laravel_has_many_deep::{CompositeKey, Key, Through};

// $this->hasManyDeep(Like::class, [Post::class], [null, ['likeable_type', 'likeable_id']])
HasManyDeep::<User, Like>::new(Like::query, [Through::model::<Post>()])
    .foreign_keys([Key::Default, ("likeable_type", "likeable_id").into()]);

// Tag → taggables → posts → comments (morphed-by-many, then has-many)
HasManyDeep::<Tag, Comment>::new(Comment::query, [Through::table("taggables"), Through::model::<Post>()])
    .foreign_keys([None, Some("id")])
    .local_keys([Key::Default, ("taggable_type", "taggable_id").into()]);

// Composite keys (Compoships)
HasManyDeep::<Employee, Project>::new(Project::query, [Through::model::<Task>()])
    .foreign_keys([CompositeKey::new(["team_id", "work_stream_id"]).into(), "id".into()])
    .local_keys([CompositeKey::new(["team_id", "work_stream_id"]).into(), "project_id".into()]);

// A table twice, or the parent's own table: alias it (`Comment::class.' as alias'`)
HasManyDeep::<Post, Comment>::new(Comment::query, [Through::model::<Comment>().alias("alias")])
    .foreign_keys([None, Some("parent_id")]);
```

A polymorphic type column holds the other model's morph name (`#[model(morph = "..")]`, the snake
case struct name by default), where PHP stores the class name.

### Concatenating relations

`FromRelations` builds a deep relation one relation at a time, as `hasManyDeepFromRelations`.
Each step restates a `#[model]` relation attribute, with its default keys, because laravel-rust
keeps relation definitions private:

```rust,ignore
use laravel_has_many_deep::FromRelations;

// $this->hasManyDeepFromRelations($this->posts(), (new Post())->comments())
FromRelations::new(Country::query)
    .has_many_through::<User, _>(Post::query)
    .has_many(Comment::query)
    .has_many_deep();

// $this->hasManyDeepFromRelations($this->roles(), (new Role())->permissions())
FromRelations::new(User::query)
    .belongs_to_many(Role::query)
    .has_many(Permission::query)
    .filter(col("permissions.active").eq(true)) // ...WithConstraints
    .has_many_deep();
```

Steps: `has_many`, `has_one`, `belongs_to`, `belongs_to_many`, `morph_many`, `morph_one`,
`morph_to_many`, `morphed_by_many`, `has_many_through`, each with an `_by` variant (or explicit
table and column arguments) for custom keys, plus `deep(&relation)` to append an existing
`HasManyDeep`. `HasManyDeep::concat` joins two deep relations end to end, and
`HasManyDeep::reverse` turns one around (`hasManyDeepFromReverse`).

### Soft deletes

laravel-rust models have no `SoftDeletes`, so a relation names its soft-deleting tables:
`Through::model::<User>().soft_deletes()` for an intermediate table and
`HasManyDeep::soft_deletes()` for the related model add `deleted_at is null`.
`with_trashed()` lifts the related model's filter and
`with_trashed_columns(["users.deleted_at"])` an intermediate table's, as in PHP.

### Intermediate and pivot columns

```rust,ignore
// Country -> users -> role_user -> roles -> permissions
let permissions = Country::permissions()
    .with_intermediate(Role::query)              // withIntermediate(Role::class)
    .with_pivot("role_user", ["expires_at"])     // withPivot('role_user', ['expires_at'])
    .get_deep(&country)                          // or load_deep(&countries)
    .await?;
let role: Option<&Role> = permissions[0].intermediate::<Role>("role");
let expires: Option<String> = permissions[0].pivot("role_user").unwrap().get("expires_at")?;
let typed: RoleUser = permissions[0].pivot("role_user").unwrap().deserialize()?;
```

`Deep<R>` derefs to the related model. Intermediate models are read with one more query per
model type (per 1000 intermediate models), whose keys a subquery of the relation selects; pivot
columns come with the related rows.

## How it works

- **Lazy** (`query`, `get`): the related model's query, joined to every intermediate table from
  the related end, filtered by the first table's columns equal to the parent's key, plus the
  polymorphic type filters, the soft-delete filters and the relation's clauses. It's a
  `Builder<R>`, so everything laravel-rust does with a model query works on it.
- **Eager** (`load`, `load_deep`): the same query without the parent filter, with
  `{related}.*` and the first table's key columns selected as `laravel_through_key` (and
  `laravel_through_key_1`, ... for a composite key), restricted to the parents' keys (at most
  1000 a query), and matched back to the parents by key. One query for all the parents.
- **Existence** (`exists`, `exists_where`): `parent.key in (select first_table.key from ...)`,
  an uncorrelated subquery, so a relation through the parent's own table needs no alias. A
  composite leading key uses a correlated `exists`.
- **Count** (`count`, `count_where`): a correlated `(select count(*) ...)`. When the relation
  passes through the parent's own table, alias that table, as PHP's `HasTableAlias` requires.
- **Vector searches**: a text given to `similar_to` or `cosine_distance` (laravel-rust's `ai`
  feature) works in every query of a relation: on `query(..)?`, in `load_with` / `load_where`, in
  `exists_where` / `count_where` and in the relation's own `filter` / `order_by`. laravel-rust
  embeds it when the query runs, on the databases whose vectors it supports.
- **Lost connections**: every query of a relation is a `select`. laravel-rust 0.5 runs one again
  when its connection drops, which changes nothing in the database. It doesn't repeat cursors or
  queries inside a transaction: those return the error.

## Compared with eloquent-has-many-deep (PHP)

| Feature | PHP | This crate |
| --- | --- | --- |
| `hasManyDeep` / `hasOneDeep` over any number of tables | ✓ | ✓ `HasManyDeep::new`, `HasOneDeep::new`, `.one()` |
| Has-many, belongs-to, pivot (belongs-to-many) hops | ✓ | ✓ |
| Morph-many, morph-to-many, morphed-by-many hops (`[type, id]` keys) | ✓ | ✓ `Key::Morph`, `("type", "id").into()` |
| Custom keys, `null` for the default | ✓ | ✓ `foreign_keys` / `local_keys`, `Key::Default` or `None` |
| Composite keys (`CompositeKey`, Compoships) | ✓ | ✓ `CompositeKey` |
| Table aliases (`Model::class.' as alias'`) | ✓ | ✓ `Through::alias` for intermediate tables |
| Custom table (`Model::class.' from table'`) | ✓ | ✓ `Through::from` for intermediate tables; — for the related model |
| Lazy loading (`$country->comments`) | ✓ | ✓ `get(&country)` |
| Relation query (`$country->comments()->...`, `paginate`, `chunk`, `cursorPaginate`) | ✓ | ✓ `query(&country)` returns a `Builder<R>` |
| Eager loading (`with('comments')`, `load('comments')`) | ✓ | ✓ `load(&parents)` → one list per parent; not through laravel-rust's `with` |
| Eager loading constraints | ✓ | ✓ `load_where(&parents, condition)` for one or many, or `load_with(&parents, \|q\| ...)`, applied per batch of 1000 parents (100 for a composite key) |
| Nested eager loads (`with('comments.likes')`) | ✓ | ✓ through laravel-rust: `.query(..)?.with(..)`, or `ModelList::load` on each loaded list (a `with` inside `load_with`'s clauses doesn't run) |
| `has`, `whereHas`, `doesntHave` | ✓ | ✓ `exists()`, `exists_where(..)`, `!exists()` as conditions |
| `withCount` | ✓ | ✓ `count()` / `count_where(..)` as an expression to compare, select or order by |
| Self relations in existence queries | ✓ (hash alias) | ✓ (uncorrelated `in`) |
| Self relations in counts | ✓ with `HasTableAlias` | ✓ with `Through::alias` on the intermediate table; — when the related model is the parent's (the count fails) |
| Connection of the parent (`$model->getConnectionName()`) | ✓ | — `connection("name")` on the relation |
| Soft deletes of the related and intermediate models | ✓ (`SoftDeletes`) | ✓ declared with `soft_deletes()` |
| `withTrashed()`, `withTrashed('users.deleted_at')` | ✓ | ✓ `with_trashed()`, `with_trashed_columns([..])` |
| `withIntermediate(Post::class, $columns, 'accessor')` | ✓ (same row) | ✓ `with_intermediate(Post::query)` / `_as` (one more query, whole model); no column list, nor a table read `from` another |
| Nested accessors (`'post.user'`) | ✓ | — (flat accessors on `Deep<R>`) |
| `withPivot('table', $columns, $class, $accessor, $postProcessor)` | ✓ | ✓ `with_pivot` / `with_pivot_as`; `Pivot::get` / `deserialize` instead of a class or post-processor |
| `withPivot('table')` reading every column | ✓ (schema listing) | — (list the columns) |
| Intermediate and pivot columns with `paginate` / `chunk` | ✓ | — (`get_deep` / `load_deep` only) |
| `hasManyDeepFromRelations` with native relations | ✓ (the relation objects) | ✓ `FromRelations` steps restating `#[model]` relations |
| `...FromRelationsWithConstraints` | ✓ (copies the relations' wheres) | ✓ `FromRelations::filter` / `order_by` |
| Concatenating deep relations | ✓ | ✓ `FromRelations::deep`, `HasManyDeep::concat` |
| `hasManyDeepFromReverse` / `hasOneDeepFromReverse` | ✓ | ✓ `reverse(Parent::query)` (`.one()` for one) |
| `one()` | ✓ | ✓ |
| `withDefault()` on `HasOneDeep` | ✓ | — (`get` returns `Option<R>`) |
| Closures as keys (custom joins) | ✓ | — |
| Third-party relations (JSON relations, adjacency list, has-many-merged) | ✓ | — |
| Polymorphic local key on the far parent | — | — |
| IDE helper hook, `getThroughParents` & co. | ✓ | — |

### What laravel-rust 0.5's public API leaves out

- **No generic query start.** Only `#[model]`'s inherent `Model::query()` starts a model query
  (`laravel::model::__query` is hidden), so relations take `Comment::query` where PHP takes
  `Comment::class`.
- **Relations are closed.** `Relation`, `AnyRelation` and `Definition` are `#[doc(hidden)]`, so a
  `HasManyDeep` can't be a `#[model]` field, a `with(...)`/`has(...)`/`with_count(...)` argument,
  or read the keys of an existing `#[model]` relation. Hence the explicit `load`/`exists`/`count`
  methods, and `FromRelations` steps instead of `Post::comments`. laravel-rust's
  `with_where`, `with_required` and `load_where` take `#[model]` relations too, so a deep relation
  doesn't go through them: `load_where` / `load_with` on the relation filter its eager load, and
  `filter(relation.exists())` keeps only the parents that have related rows, as `with_required`
  does.
- **A model's connection is hidden** (`Model::__connection` is `#[doc(hidden)]`), so a relation
  can't run on the connection its parent was read from, as PHP's does: it runs on the one its
  intermediate and related models declare with `#[model(connection)]` (models declaring
  different ones fail its queries), else the parent model's, else the default. Name another with
  `HasManyDeep::connection("tenant")`. Every query of the relation, intermediate models
  included, runs on that one connection. For the same reason `load` reads every parent's rows
  from that connection, where laravel-rust's own `load` queries each model's connection.
- **Rows read outside a model query don't remember their connection.** `FromRow::__read_from` is
  hidden, so models from `load`/`load_deep` (an untyped query, to read `laravel_through_key`)
  write to the default connection. Models from `get`/`query` are read by laravel-rust itself and
  don't have this limit.
- **No dynamic column values.** `Row::value` is crate-private, so keys are matched as integers
  or text (a `Ulid` key whatever its case, as laravel-rust's own relations match it, so the
  uppercase ULIDs laravel-rust 0.3 stored still load on MySQL; PostgreSQL and SQLite no longer
  find them, and laravel-rust's upgrade guide asks to lowercase them there), and pivot columns read as the first of the types laravel-rust decodes that fits
  (integer, float, text, decimal, boolean, date and time, JSON, bytes).
- **`#[join_row]` rows can't be decoded from outside** (`JoinRow::__from_row` is hidden), so
  pivots are a `Pivot` map instead of a typed join row.
- **No `SoftDeletes`.** Soft deletes are declared on the relation.

## Tests

```sh
scripts/check
```

runs formatting, clippy (pedantic, `-D warnings`), the tests, doctests and docs. The integration
tests port the PHP package's fixture and test cases (`HasManyDeepTest`, `HasOneDeepTest`,
`CompositeKeyTest`, `IntermediateTableTest`, `ConcatenationTest`, `ReversingTest`) onto in-memory
SQLite. The same scenarios run on PostgreSQL and MySQL, with a test that drops the connection
during a deep load, ignored unless a server is given. PostgreSQL needs the pgvector extension, for
the vector searches:

```sh
HAS_MANY_DEEP_TEST_POSTGRES_URL=postgres://postgres:secret@127.0.0.1/has_many_deep \
  cargo test --features database-postgres --test postgres -- --ignored --test-threads=1
```

```sh
HAS_MANY_DEEP_TEST_MYSQL_URL=mysql://root:secret@127.0.0.1/has_many_deep \
  cargo test --features database-mysql --test mysql -- --ignored --test-threads=1
```

## License

MIT, as the PHP package. See [LICENSE](LICENSE).
