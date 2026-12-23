//! The PHP package's test fixture (`tests/TestCase.php`, `tests/Models`), shared by the SQLite,
//! PostgreSQL and MySQL tests.
//!
//! laravel-rust models have no `SoftDeletes`, so the relations mark the soft-deleting tables
//! (`users`, `comments`) with `Through::soft_deletes` and `HasManyDeep::soft_deletes`.

#![allow(dead_code, missing_docs)]

use std::sync::{Arc, Mutex};

use laravel::Application;
use laravel::db::{self, Values, col};
use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::str::{Ulid, Uuid};
use laravel::time::Timestamp;
use laravel_has_many_deep::{CompositeKey, FromRelations, HasManyDeep, HasOneDeep, Key, Through};

#[model]
pub struct Country {
    pub id: i64,
}

#[model]
pub struct Locker {
    pub id: Uuid,
    pub user_id: i64,
}

#[model]
pub struct LockerItem {
    pub id: i64,
    pub locker_id: Uuid,
}

#[model]
pub struct Vault {
    pub id: u64,
}

#[model]
pub struct VaultItem {
    pub id: i64,
    pub vault_id: u64,
}

#[model]
pub struct Shelf {
    pub id: Ulid,
}

#[model]
pub struct Bin {
    pub id: Ulid,
    pub shelf_id: Ulid,
}

#[model]
pub struct BinItem {
    pub id: i64,
    pub bin_id: Ulid,
}

impl Shelf {
    /// Shelf -> bins -> bin items, every key a ULID.
    pub fn bin_items() -> HasManyDeep<Shelf, BinItem> {
        HasManyDeep::new(BinItem::query, [Through::model::<Bin>()])
    }
}

#[model]
pub struct Cabinet {
    pub id: i64,
}

/// Keyed by a plain string, which may look like a ULID.
#[model]
pub struct Drawer {
    pub id: String,
    pub cabinet_id: i64,
}

#[model]
pub struct DrawerItem {
    pub id: i64,
    pub drawer_id: String,
}

impl Cabinet {
    /// Cabinet -> drawers (string keys) -> drawer items.
    pub fn drawer_items() -> HasManyDeep<Cabinet, DrawerItem> {
        HasManyDeep::new(DrawerItem::query, [Through::model::<Drawer>()])
    }
}

#[model]
pub struct User {
    pub id: i64,
    pub country_id: i64,
    pub team_id: i64,
}

#[model]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub published: bool,
}

#[model]
pub struct Comment {
    pub id: i64,
    pub post_id: i64,
    pub parent_id: Option<i64>,
}

/// `countries` on a connection the tests don't configure.
#[model(table = "countries", connection = "missing")]
pub struct MissingCountry {
    pub id: i64,
}

/// `posts` on a connection the tests don't configure.
#[model(table = "posts", connection = "missing")]
pub struct MissingPost {
    pub id: i64,
    pub user_id: i64,
}

/// `comments` on another connection the tests don't configure.
#[model(table = "comments", connection = "other")]
pub struct OtherComment {
    pub id: i64,
    pub post_id: i64,
}

#[model]
pub struct Club {
    pub id: i64,
    pub user_id: i64,
}

#[model]
pub struct Team {
    pub id: i64,
    pub club_id: i64,
}

#[model]
pub struct Role {
    pub id: i64,
}

#[model]
pub struct Permission {
    pub id: i64,
    pub role_id: i64,
}

#[model]
pub struct Like {
    pub id: i64,
    pub likeable_type: String,
    pub likeable_id: i64,
    pub user_id: i64,
}

#[model]
pub struct Tag {
    pub id: i64,
}

#[model]
pub struct Project {
    pub id: i64,
}

#[model]
pub struct Task {
    pub id: i64,
    pub project_id: i64,
    pub team_id: i64,
    pub work_stream_id: i64,
}

#[model]
pub struct Employee {
    pub id: i64,
    pub team_id: i64,
    pub work_stream_id: i64,
}

/// The soft-deleting `users` table.
pub fn users() -> Through {
    Through::model::<User>().soft_deletes()
}

/// The soft-deleting `comments` table under `alias`.
fn comments_as(alias: &str) -> Through {
    Through::model::<Comment>().alias(alias).soft_deletes()
}

impl Country {
    /// Country -> users -> lockers (uuid keys) -> locker items.
    pub fn locker_items() -> HasManyDeep<Country, LockerItem> {
        HasManyDeep::new(LockerItem::query, [users(), Through::model::<Locker>()])
    }

    pub fn comments() -> HasManyDeep<Country, Comment> {
        HasManyDeep::new(Comment::query, [users(), Through::model::<Post>()]).soft_deletes()
    }

    pub fn comment() -> HasOneDeep<Country, Comment> {
        HasOneDeep::new(Comment::query, [users(), Through::model::<Post>()])
            .map(HasManyDeep::soft_deletes)
    }

    pub fn comments_with_trashed_users() -> HasManyDeep<Country, Comment> {
        Self::comments().with_trashed_columns(["users.deleted_at"])
    }

    /// `posts()`, a has-many-through via the soft-deleting users, then `Post::comments`.
    fn posts_then_comments() -> FromRelations<Country, Comment> {
        FromRelations::new(Country::query)
            .has_many(User::query)
            .soft_deletes()
            .has_many(Post::query)
            .has_many(Comment::query)
            .soft_deletes()
    }

    pub fn comments_from_relations() -> HasManyDeep<Country, Comment> {
        Self::posts_then_comments().has_many_deep()
    }

    pub fn comment_from_relations() -> HasOneDeep<Country, Comment> {
        Self::posts_then_comments().has_one_deep()
    }

    pub fn comments_from_relations_with_constraints() -> HasManyDeep<Country, Comment> {
        Self::posts_then_comments()
            .filter(col("posts.published").eq(true))
            .has_many_deep()
    }

    pub fn comment_from_relations_with_constraints() -> HasOneDeep<Country, Comment> {
        Self::posts_then_comments()
            .filter(col("posts.published").eq(true))
            .order_by(Comment::id.desc())
            .has_one_deep()
    }

    pub fn comments_from_relations_with_trashed_final_related_model()
    -> HasManyDeep<Country, Comment> {
        Self::comments_from_relations().with_trashed()
    }

    pub fn comments_from_relations_with_trashed_parents() -> HasManyDeep<Country, Comment> {
        Self::comments_from_relations().with_trashed_columns(["users.deleted_at"])
    }

    pub fn comments_from_relations_with_custom_through_table() -> HasManyDeep<Country, Comment> {
        HasManyDeep::new(
            Comment::query,
            [
                Through::model::<User>().from("my_users").soft_deletes(),
                Through::model::<Post>(),
            ],
        )
        .soft_deletes()
    }

    pub fn permissions() -> HasManyDeep<Country, Permission> {
        HasManyDeep::new(
            Permission::query,
            [
                users(),
                Through::table("role_user"),
                Through::model::<Role>(),
            ],
        )
    }

    pub fn permissions_with_pivot_alias() -> HasManyDeep<Country, Permission> {
        HasManyDeep::new(
            Permission::query,
            [
                users(),
                Through::table("role_user").alias("alias"),
                Through::model::<Role>(),
            ],
        )
    }

    pub fn permissions_from_relations() -> HasManyDeep<Country, Permission> {
        FromRelations::new(Country::query)
            .deep(&Self::permissions())
            .has_many_deep()
    }

    pub fn roles() -> HasManyDeep<Country, Role> {
        HasManyDeep::new(Role::query, [users(), Through::table("role_user")])
    }
}

impl User {
    pub fn likes() -> HasManyDeep<User, Like> {
        HasManyDeep::new(Like::query, [Through::model::<Post>()])
            .foreign_keys([Key::Default, ("likeable_type", "likeable_id").into()])
    }

    pub fn permissions() -> HasManyDeep<User, Permission> {
        HasManyDeep::new(
            Permission::query,
            [Through::table("role_user"), Through::model::<Role>()],
        )
    }

    pub fn permissions_from_relations() -> HasManyDeep<User, Permission> {
        FromRelations::new(User::query)
            .belongs_to_many(Role::query)
            .has_many(Permission::query)
            .has_many_deep()
    }

    /// Users of the teams of the user's clubs; the related users soft-delete.
    pub fn players() -> HasManyDeep<User, User> {
        HasManyDeep::new(
            User::query,
            [Through::model::<Club>(), Through::model::<Team>()],
        )
        .soft_deletes()
    }

    pub fn tags_from_relations() -> HasManyDeep<User, Tag> {
        FromRelations::new(User::query)
            .has_many(Post::query)
            .morph_to_many(Tag::query, "taggable", "taggables")
            .has_many_deep()
    }

    /// Posts of the users of the user's team. The team's users are joined under an alias, as
    /// the PHP fixture's `UserWithAliasTrait`.
    pub fn team_posts() -> HasManyDeep<User, Post> {
        HasManyDeep::new(
            Post::query,
            [
                Through::model::<Team>(),
                Through::model::<User>().alias("alias").soft_deletes(),
            ],
        )
        .foreign_keys([Some("id"), None, Some("user_id")])
        .local_keys(["users.team_id"])
    }
}

impl Post {
    pub fn comment_replies() -> HasManyDeep<Post, Comment> {
        HasManyDeep::new(Comment::query, [comments_as("alias")])
            .foreign_keys([None, Some("parent_id")])
            .soft_deletes()
    }

    pub fn comment_replies_from_relations() -> HasManyDeep<Post, Comment> {
        FromRelations::new(Post::query)
            .has_many(Comment::query)
            .alias("alias")
            .soft_deletes()
            .has_many_by(Comment::query, "parent_id", "id")
            .soft_deletes()
            .has_many_deep()
    }

    pub fn nested_comment_replies() -> HasManyDeep<Post, Comment> {
        HasManyDeep::new(
            Comment::query,
            [comments_as("alias"), comments_as("alias2")],
        )
        .foreign_keys([None, Some("parent_id"), Some("parent_id")])
        .soft_deletes()
    }

    /// Posts of the users who liked the post.
    pub fn posts() -> HasManyDeep<Post, Post> {
        HasManyDeep::new(
            Post::query,
            [Through::model::<Like>(), Through::model::<User>()],
        )
        .foreign_keys([Key::morph("likeable_type", "likeable_id"), "id".into()])
        .local_keys([None, Some("user_id")])
    }

    pub fn users() -> HasManyDeep<Post, User> {
        HasManyDeep::new(User::query, [Through::model::<Like>()])
            .foreign_keys([Key::morph("likeable_type", "likeable_id"), "id".into()])
            .local_keys([None, Some("user_id")])
            .soft_deletes()
    }

    pub fn users_from_relations() -> HasManyDeep<Post, User> {
        FromRelations::new(Post::query)
            .morph_many(Like::query, "likeable")
            .belongs_to(User::query)
            .soft_deletes()
            .has_many_deep()
    }
}

impl Comment {
    pub fn user() -> HasOneDeep<Comment, User> {
        HasOneDeep::new(User::query, [Through::model::<Post>()]).map(|relation| {
            relation
                .foreign_keys(["id", "id"])
                .local_keys(["post_id", "user_id"])
                .soft_deletes()
        })
    }

    pub fn tags() -> HasManyDeep<Comment, Tag> {
        Tag::comments().reverse(Tag::query)
    }

    pub fn country() -> HasOneDeep<Comment, Country> {
        Country::comments_from_relations()
            .reverse(Country::query)
            .one()
    }

    pub fn country_with_custom_through_table() -> HasOneDeep<Comment, Country> {
        Country::comments_from_relations_with_custom_through_table()
            .reverse(Country::query)
            .one()
    }

    pub fn root_post() -> HasOneDeep<Comment, Post> {
        Post::nested_comment_replies().reverse(Post::query).one()
    }
}

impl Permission {
    pub fn countries() -> HasManyDeep<Permission, Country> {
        Country::permissions_with_pivot_alias().reverse(Country::query)
    }
}

impl Tag {
    pub fn comments() -> HasManyDeep<Tag, Comment> {
        HasManyDeep::new(
            Comment::query,
            [Through::table("taggables"), Through::model::<Post>()],
        )
        .foreign_keys([None, Some("id")])
        .local_keys([Key::Default, ("taggable_type", "taggable_id").into()])
        .soft_deletes()
    }

    pub fn comments_from_relations() -> HasManyDeep<Tag, Comment> {
        FromRelations::new(Tag::query)
            .morphed_by_many(Post::query, "taggable", "taggables")
            .has_many(Comment::query)
            .soft_deletes()
            .has_many_deep()
    }
}

impl Employee {
    pub fn projects() -> HasManyDeep<Employee, Project> {
        let key = || CompositeKey::new(["team_id", "work_stream_id"]);
        HasManyDeep::new(Project::query, [Through::model::<Task>()])
            .foreign_keys([Key::from(key()), "id".into()])
            .local_keys([Key::from(key()), "project_id".into()])
    }

    pub fn projects_from_relations() -> HasManyDeep<Employee, Project> {
        let key = || CompositeKey::new(["team_id", "work_stream_id"]);
        FromRelations::new(Employee::query)
            .has_many_by(Task::query, key(), key())
            .belongs_to(Project::query)
            .has_many_deep()
    }
}

impl Project {
    pub fn employees() -> HasManyDeep<Project, Employee> {
        let key = || Key::from(CompositeKey::new(["team_id", "work_stream_id"]));
        HasManyDeep::new(Employee::query, [Through::model::<Task>()])
            .foreign_keys([Key::Default, key()])
            .local_keys([Key::Default, key()])
    }

    pub fn employees_from_relations() -> HasManyDeep<Project, Employee> {
        let key = || CompositeKey::new(["team_id", "work_stream_id"]);
        FromRelations::new(Project::query)
            .has_many(Task::query)
            .belongs_to_by(Employee::query, key(), key())
            .has_many_deep()
    }
}

db::migrations!(pub fn migrations = "tests/migrations");

/// An application on an in-memory SQLite database with the PHP package's rows.
pub fn sqlite() -> Application {
    app("sqlite", "sqlite::memory:")
}

/// An application on the database at `url`, wiped and seeded with the PHP package's rows.
pub fn app(connection: &str, url: &str) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", url)
        .with_migrations(migrations())
        .refresh_database()
        .seed(seed)
        .create()
}

async fn insert(table: &str, rows: Vec<Values>) -> laravel::Result<()> {
    db::table(table).insert(rows).await?;
    Ok(())
}

fn ids(ids: &[i64]) -> Vec<Values> {
    ids.iter().map(|id| Values::new().set("id", *id)).collect()
}

/// The rows of the PHP package's `TestCase::seedDatabase`. Morph types hold laravel-rust's
/// morph names (`post`, `comment`) where PHP stores class names.
// One fixture, as the PHP package's `TestCase`.
#[allow(clippy::too_many_lines)]
pub async fn seed() -> laravel::Result<()> {
    let deleted = || Some(Timestamp::now());
    insert("countries", ids(&[1, 2, 3])).await?;
    let user = |id: i64, country: i64, team: i64, deleted_at: Option<Timestamp>| {
        Values::new()
            .set("id", id)
            .set("country_id", country)
            .set("team_id", team)
            .set("deleted_at", deleted_at)
    };
    insert(
        "users",
        vec![
            user(11, 1, 51, None),
            user(12, 1, 51, None),
            user(13, 1, 52, deleted()),
            user(14, 2, 53, None),
        ],
    )
    .await?;
    let post = |id: i64, user: i64, published: bool| {
        Values::new()
            .set("id", id)
            .set("user_id", user)
            .set("published", published)
    };
    insert(
        "posts",
        vec![
            post(21, 11, true),
            post(22, 12, false),
            post(23, 13, true),
            post(24, 14, true),
        ],
    )
    .await?;
    let comment = |id: i64, post: i64, parent: Option<i64>, deleted_at: Option<Timestamp>| {
        Values::new()
            .set("id", id)
            .set("post_id", post)
            .set("parent_id", parent)
            .set("deleted_at", deleted_at)
    };
    insert(
        "comments",
        vec![
            comment(31, 21, None, None),
            comment(32, 22, None, None),
            comment(33, 23, None, None),
            comment(34, 24, None, None),
            comment(35, 24, Some(34), None),
            comment(36, 24, Some(35), None),
            comment(37, 21, None, deleted()),
        ],
    )
    .await?;
    let owned = |id: i64, column: &str, owner: i64| Values::new().set("id", id).set(column, owner);
    insert(
        "clubs",
        vec![
            owned(41, "user_id", 11),
            owned(42, "user_id", 12),
            owned(43, "user_id", 13),
        ],
    )
    .await?;
    insert(
        "teams",
        vec![
            owned(51, "club_id", 41),
            owned(52, "club_id", 42),
            owned(53, "club_id", 43),
        ],
    )
    .await?;
    insert("roles", ids(&[61])).await?;
    insert("permissions", vec![owned(71, "role_id", 61)]).await?;
    insert(
        "role_user",
        vec![
            Values::new()
                .set("role_id", 61)
                .set("user_id", 11)
                .set("expires_at", Some(EXPIRES_AT.parse::<Timestamp>()?))
                .set("weight", Some("1.50".parse::<Decimal>()?))
                .set("meta", Some(serde_json::json!({"level": 2}))),
        ],
    )
    .await?;
    let like = |id: i64, kind: &str, likeable: i64, user: i64| {
        Values::new()
            .set("id", id)
            .set("likeable_type", kind.to_owned())
            .set("likeable_id", likeable)
            .set("user_id", user)
    };
    insert(
        "likes",
        vec![
            like(81, "post", 21, 11),
            like(82, "post", 23, 12),
            like(83, "comment", 31, 11),
            like(84, "comment", 32, 12),
        ],
    )
    .await?;
    insert("tags", ids(&[91, 92])).await?;
    let taggable = |tag: i64, kind: &str, id: i64| {
        Values::new()
            .set("tag_id", tag)
            .set("taggable_type", kind.to_owned())
            .set("taggable_id", id)
    };
    insert(
        "taggables",
        vec![taggable(91, "post", 21), taggable(92, "comment", 32)],
    )
    .await?;
    insert("projects", ids(&[101, 102, 103, 104])).await?;
    insert("work_streams", ids(&[111, 112, 113])).await?;
    let task = |id: i64, project: i64, team: i64, stream: i64| {
        Values::new()
            .set("id", id)
            .set("project_id", project)
            .set("team_id", team)
            .set("work_stream_id", stream)
    };
    insert(
        "tasks",
        vec![
            task(121, 101, 51, 111),
            task(122, 102, 51, 111),
            task(123, 103, 52, 111),
            task(124, 104, 51, 113),
        ],
    )
    .await?;
    let employee = |id: i64, team: i64, stream: i64| {
        Values::new()
            .set("id", id)
            .set("team_id", team)
            .set("work_stream_id", stream)
    };
    insert(
        "employees",
        vec![
            employee(131, 51, 111),
            employee(132, 51, 111),
            employee(133, 52, 111),
            employee(134, 51, 114),
        ],
    )
    .await?;
    let locker = |id: &str, user: i64| {
        Ok::<_, laravel::Error>(
            Values::new()
                .set("id", id.parse::<Uuid>()?)
                .set("user_id", user),
        )
    };
    insert(
        "lockers",
        vec![locker(LOCKERS[0], 11)?, locker(LOCKERS[1], 12)?],
    )
    .await?;
    let item = |id: i64, locker: &str| {
        Ok::<_, laravel::Error>(
            Values::new()
                .set("id", id)
                .set("locker_id", locker.parse::<Uuid>()?),
        )
    };
    insert(
        "locker_items",
        vec![item(151, LOCKERS[0])?, item(152, LOCKERS[1])?],
    )
    .await
}

/// The time `role_user`'s row expires.
pub const EXPIRES_AT: &str = "2026-12-31T10:00:00Z";
/// The keys of the `lockers` rows, of users 11 and 12.
pub const LOCKERS: [&str; 2] = [
    "0b9a6f2e-4d1c-4f3a-9e8b-1a2b3c4d5e6f",
    "7c3e1d2a-8b4f-4e6d-a1c2-f3e4d5c6b7a8",
];

/// Record the SQL of every query from now on.
pub fn record_queries() -> Arc<Mutex<Vec<String>>> {
    let queries = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&queries);
    db::listen(move |query| recorded.lock().unwrap().push(query.sql.clone()));
    queries
}

/// The SQL recorded since the last call, emptying the record.
pub fn take(queries: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    std::mem::take(&mut *queries.lock().unwrap())
}

pub mod lost_connection;
pub mod scenarios;

/// One test per scenario of [`scenarios`], on the application that `app` returns.
#[macro_export]
macro_rules! scenario_tests {
    ($(#[$attribute:meta])* app = $app:path) => {
        $crate::scenario_tests!(
            [$(#[$attribute])*] app = $app;
            lazy_loading,
            lazy_loading_with_leading_belongs_to_many,
            lazy_loading_with_intermediate_belongs_to_many,
            lazy_loading_with_trailing_belongs_to_many,
            lazy_loading_with_leading_morph_many,
            lazy_loading_with_trailing_morph_many,
            lazy_loading_with_morphed_by_many,
            lazy_loading_with_alias,
            lazy_loading_with_null_key,
            eager_loading,
            eager_loading_with_leading_morph_many,
            eager_loading_with_trailing_morph_many,
            eager_loading_with_morphed_by_many,
            eager_loading_with_constraints,
            filtered_eager_load_preserves_parent_slots,
            eager_loading_runs_one_query,
            existence_query,
            existence_query_with_condition,
            existence_query_with_leading_morph_many,
            existence_query_with_trailing_morph_many,
            existence_query_with_morphed_by_many,
            existence_query_for_self_relation,
            existence_query_for_self_relation_with_leading_morph_many,
            count_for_through_self_relation,
            count_with_trashed_intermediate,
            with_trashed,
            with_trashed_intermediate,
            one,
            query_paginates_and_filters,
            has_one_deep_lazy_loading,
            has_one_deep_lazy_loading_without_result,
            has_one_deep_eager_loading,
            composite_key_lazy_loading_with_leading_key,
            composite_key_lazy_loading_with_intermediate_key,
            composite_key_eager_loading_with_leading_key,
            composite_key_eager_loading_with_intermediate_key,
            composite_key_existence_query_with_leading_key,
            composite_key_existence_query_with_intermediate_key,
            with_intermediate,
            with_pivot,
            with_pivot_into_struct,
            intermediate_table_errors,
            concatenation,
            concatenation_with_belongs_to_many,
            concatenation_with_morph_many_and_belongs_to,
            concatenation_with_morph_to_many,
            concatenation_with_morphed_by_many,
            concatenation_with_deep_relation,
            concatenation_with_alias,
            concatenation_with_constraints,
            concatenation_with_trashed_final_related_model,
            concatenation_with_trashed_parents,
            concatenation_with_composite_keys,
            concatenation_has_one_deep,
            concat_deep_relations,
            reversing_has_many_deep,
            reversing_has_one_deep,
            reversing_with_alias,
            reversing_with_pivot_alias,
            custom_through_table,
            unresolvable_keys_fail,
            existence_negated_with_null_keys,
            count_of_ordered_relation,
            count_through_parent_table_fails,
            empty_composite_keys_fail,
            alias_on_related_table_fails,
            connection_is_used,
            intermediate_from_other_table_fails,
            has_one_deep_get_deep,
            with_pivot_of_typed_columns,
            pivot_like_column_is_ignored,
            composite_eager_loading_of_many_parents,
            intermediate_with_uuid_key,
            ulid_keys,
            uppercase_ulid_rows,
            case_distinct_string_keys,
            connection_reaches_intermediates,
            conflicting_connections_fail,
            declared_connections_are_used,
            intermediates_of_one_related_model_read_once,
            unsigned_keys_above_i64,
            intermediates_of_joined_query_function,
            relations_only_read,
            searches_by_text,
        );
    };
    ($attributes:tt app = $app:path; $($name:ident),+ $(,)?) => {
        $($crate::scenario_tests!(@one $attributes $app, $name);)+
    };
    (@one [$($attribute:tt)*] $app:path, $name:ident) => {
        #[laravel::test(app = $app)]
        $($attribute)*
        async fn $name() -> laravel::Result<()> {
            common::scenarios::$name().await
        }
    };
}
