use laravel::db::Transaction;

/// The PHP package's test schema (`tests/TestCase.php`).
// One fixture, as the PHP package's `TestCase`.
#[allow(clippy::too_many_lines)]
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("countries", |table| {
            table.id();
        })
        .await?;
    tx.schema()
        .create("users", |table| {
            table.id();
            table.big_integer("country_id");
            table.big_integer("team_id");
            table.soft_deletes();
        })
        .await?;
    tx.schema()
        .create("posts", |table| {
            table.id();
            table.big_integer("user_id");
            table.boolean("published");
        })
        .await?;
    tx.schema()
        .create("comments", |table| {
            table.id();
            table.big_integer("post_id");
            table.big_integer("parent_id").nullable();
            table.soft_deletes();
        })
        .await?;
    tx.schema()
        .create("clubs", |table| {
            table.id();
            table.big_integer("user_id");
        })
        .await?;
    tx.schema()
        .create("teams", |table| {
            table.id();
            table.big_integer("club_id");
        })
        .await?;
    tx.schema()
        .create("roles", |table| {
            table.id();
        })
        .await?;
    tx.schema()
        .create("permissions", |table| {
            table.id();
            table.big_integer("role_id");
            // Not in the PHP fixture: a column that looks like an alias of `with_pivot`.
            table.big_integer("laravel_pivot_0_9").nullable();
        })
        .await?;
    tx.schema()
        .create("role_user", |table| {
            table.big_integer("role_id");
            table.big_integer("user_id");
            // Not in the PHP fixture: pivot columns of other types.
            table.timestamp("expires_at").nullable();
            table.decimal("weight", 8, 2).nullable();
            table.json("meta").nullable();
        })
        .await?;
    tx.schema()
        .create("likes", |table| {
            table.id();
            table.string("likeable_type");
            table.big_integer("likeable_id");
            table.big_integer("user_id");
        })
        .await?;
    tx.schema()
        .create("tags", |table| {
            table.id();
        })
        .await?;
    tx.schema()
        .create("taggables", |table| {
            table.big_integer("tag_id");
            table.string("taggable_type");
            table.big_integer("taggable_id");
        })
        .await?;
    tx.schema()
        .create("projects", |table| {
            table.id();
        })
        .await?;
    tx.schema()
        .create("work_streams", |table| {
            table.id();
        })
        .await?;
    tx.schema()
        .create("tasks", |table| {
            table.id();
            table.big_integer("project_id");
            table.big_integer("team_id");
            table.big_integer("work_stream_id");
        })
        .await?;
    tx.schema()
        .create("employees", |table| {
            table.id();
            table.big_integer("team_id");
            table.big_integer("work_stream_id");
        })
        .await?;
    // Not in the PHP fixture: keys of other types.
    tx.schema()
        .create("lockers", |table| {
            table.uuid("id").primary();
            table.big_integer("user_id");
        })
        .await?;
    tx.schema()
        .create("locker_items", |table| {
            table.id();
            table.uuid("locker_id");
        })
        .await?;
    tx.schema()
        .create("vaults", |table| {
            table.big_integer("id").unsigned().primary();
        })
        .await?;
    tx.schema()
        .create("vault_items", |table| {
            table.id();
            table.big_integer("vault_id").unsigned();
        })
        .await?;
    tx.schema()
        .create("shelves", |table| {
            table.ulid("id").primary();
        })
        .await?;
    tx.schema()
        .create("bins", |table| {
            table.ulid("id").primary();
            table.ulid("shelf_id");
        })
        .await?;
    tx.schema()
        .create("bin_items", |table| {
            table.id();
            table.ulid("bin_id");
        })
        .await?;
    tx.schema()
        .create("cabinets", |table| {
            table.id();
        })
        .await?;
    tx.schema()
        .create("drawers", |table| {
            table.string("id").primary();
            table.big_integer("cabinet_id");
        })
        .await?;
    tx.schema()
        .create("drawer_items", |table| {
            table.id();
            table.string("drawer_id");
        })
        .await
}
