//! One function per behaviour, run on every database. They follow the PHP package's tests
//! (`HasManyDeepTest`, `HasOneDeepTest`, `CompositeKeyTest`, `IntermediateTableTest`,
//! `ConcatenationTest`, `ReversingTest`), test by test, plus this crate's own.

use laravel::ai;
use laravel::db::{self, Vector, col, values};
use laravel::model::Model;
use laravel_has_many_deep::{CompositeKey, HasManyDeep, Key, Through};
use serde::Deserialize;

use super::*;

/// The ids of `models`, sorted: the PHP tests compare in the database's order, which only
/// SQLite's plans keep.
fn sorted<M>(models: &[M], id: impl Fn(&M) -> i64) -> Vec<i64> {
    let mut ids: Vec<i64> = models.iter().map(id).collect();
    ids.sort_unstable();
    ids
}

fn comment_ids(comments: &[Comment]) -> Vec<i64> {
    sorted(comments, |comment| comment.id)
}

async fn find<M: Model<Key = i64>>(
    query: laravel_has_many_deep::Query<M>,
    id: i64,
) -> laravel::Result<M> {
    query().find_or_fail(id).await
}

/// The users that aren't soft-deleted, as the PHP fixture's `User` queries them.
fn live_users() -> db::Builder<User> {
    User::query()
        .filter(col("users.deleted_at").is_null())
        .order_by(User::id)
}

/// `testLazyLoading`.
pub async fn lazy_loading() -> laravel::Result<()> {
    let comments = Country::comments()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31, 32]);
    Ok(())
}

/// `testLazyLoadingWithLeadingBelongsToMany`.
pub async fn lazy_loading_with_leading_belongs_to_many() -> laravel::Result<()> {
    let permissions = User::permissions()
        .get(&find(User::query, 11).await?)
        .await?;
    assert_eq!(sorted(&permissions, |permission| permission.id), [71]);
    Ok(())
}

/// `testLazyLoadingWithIntermediateBelongsToMany`.
pub async fn lazy_loading_with_intermediate_belongs_to_many() -> laravel::Result<()> {
    let permissions = Country::permissions()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(sorted(&permissions, |permission| permission.id), [71]);
    Ok(())
}

/// `testLazyLoadingWithTrailingBelongsToMany`.
pub async fn lazy_loading_with_trailing_belongs_to_many() -> laravel::Result<()> {
    let roles = Country::roles()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(sorted(&roles, |role| role.id), [61]);
    Ok(())
}

/// `testLazyLoadingWithLeadingMorphMany`.
pub async fn lazy_loading_with_leading_morph_many() -> laravel::Result<()> {
    let users = Post::users().get(&find(Post::query, 21).await?).await?;
    assert_eq!(sorted(&users, |user| user.id), [11]);
    Ok(())
}

/// `testLazyLoadingWithTrailingMorphMany`.
pub async fn lazy_loading_with_trailing_morph_many() -> laravel::Result<()> {
    let likes = User::likes().get(&find(User::query, 11).await?).await?;
    assert_eq!(sorted(&likes, |like| like.id), [81]);
    Ok(())
}

/// `testLazyLoadingWithMorphedByMany`.
pub async fn lazy_loading_with_morphed_by_many() -> laravel::Result<()> {
    let comments = Tag::comments().get(&find(Tag::query, 91).await?).await?;
    assert_eq!(comment_ids(&comments), [31]);
    Ok(())
}

/// `testLazyLoadingWithAlias`.
pub async fn lazy_loading_with_alias() -> laravel::Result<()> {
    let comments = Post::comment_replies()
        .get(&find(Post::query, 24).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [35, 36]);
    Ok(())
}

/// A parent whose local key is `NULL` relates to nothing, lazily and eagerly.
pub async fn lazy_loading_with_null_key() -> laravel::Result<()> {
    // The comments that share a comment's parent.
    let siblings = HasManyDeep::<Comment, Comment>::new(
        Comment::query,
        [Through::model::<Comment>().alias("parent")],
    )
    .foreign_keys(["id", "parent_id"])
    .local_keys(["parent_id", "id"]);
    let orphan = find(Comment::query, 31).await?;
    let reply = find(Comment::query, 36).await?;
    assert!(siblings.get(&orphan).await?.is_empty());
    assert_eq!(comment_ids(&siblings.get(&reply).await?), [36]);
    let loaded = siblings.load(&[orphan, reply]).await?;
    assert_eq!(
        loaded
            .iter()
            .map(|comments| comment_ids(comments))
            .collect::<Vec<_>>(),
        [vec![], vec![36]]
    );
    Ok(())
}

/// `testEagerLoading` and `testLazyEagerLoading`.
pub async fn eager_loading() -> laravel::Result<()> {
    let countries = Country::query().order_by(Country::id).get().await?;
    let comments = Country::comments().load(&countries).await?;
    let ids: Vec<Vec<i64>> = comments
        .iter()
        .map(|comments| comment_ids(comments))
        .collect();
    assert_eq!(ids, [vec![31, 32], vec![34, 35, 36], vec![]]);
    Ok(())
}

/// `testEagerLoadingWithLeadingMorphMany`.
pub async fn eager_loading_with_leading_morph_many() -> laravel::Result<()> {
    let posts = Post::query().order_by(Post::id).get().await?;
    let users = Post::users().load(&posts).await?;
    let ids: Vec<Vec<i64>> = users
        .iter()
        .map(|users| sorted(users, |user| user.id))
        .collect();
    assert_eq!(ids, [vec![11], vec![], vec![12], vec![]]);
    Ok(())
}

/// `testEagerLoadingWithTrailingMorphMany`.
pub async fn eager_loading_with_trailing_morph_many() -> laravel::Result<()> {
    let users = live_users().get().await?;
    let likes = User::likes().load(&users).await?;
    assert_eq!(sorted(&likes[0], |like| like.id), [81]);
    assert_eq!(sorted(&likes[1], |like| like.id), Vec::<i64>::new());
    Ok(())
}

/// `testEagerLoadingWithMorphedByMany`.
pub async fn eager_loading_with_morphed_by_many() -> laravel::Result<()> {
    let tags = Tag::query().order_by(Tag::id).get().await?;
    let comments = Tag::comments().load(&tags).await?;
    assert_eq!(comment_ids(&comments[0]), [31]);
    assert!(comments[1].is_empty());
    Ok(())
}

/// Clauses of an eager load apply to every parent's models.
pub async fn eager_loading_with_constraints() -> laravel::Result<()> {
    let countries = Country::query().order_by(Country::id).get().await?;
    let comments = Country::comments()
        .load_with(&countries, |query| query.filter(Comment::id.ne(34)))
        .await?;
    let ids: Vec<Vec<i64>> = comments
        .iter()
        .map(|comments| comment_ids(comments))
        .collect();
    assert_eq!(ids, [vec![31, 32], vec![35, 36], vec![]]);
    Ok(())
}

/// A constrained load preserves duplicate parents and empty slots.
pub async fn filtered_eager_load_preserves_parent_slots() -> laravel::Result<()> {
    let countries = Country::query().order_by(Country::id).get().await?;
    let parents = [
        countries[1].clone(),
        countries[0].clone(),
        countries[1].clone(),
        countries[2].clone(),
    ];
    let relation = Country::comments();
    let queries = record_queries();
    take(&queries);
    let mut groups = relation.load_where(&parents, Comment::id.eq(35)).await?;
    assert_eq!(take(&queries).len(), 1);
    assert_eq!(
        groups
            .iter()
            .map(|group| comment_ids(group))
            .collect::<Vec<_>>(),
        [vec![35], vec![], vec![35], vec![]]
    );
    groups[0].clear();
    assert_eq!(comment_ids(&groups[2]), [35]);
    let one = Country::comment()
        .load_where(&parents, Comment::id.eq(35))
        .await?;
    assert_eq!(
        one.iter()
            .map(|item| item.as_ref().map(|row| row.id))
            .collect::<Vec<_>>(),
        [Some(35), None, Some(35), None]
    );
    assert_eq!(
        comment_ids(&relation.load(&parents).await?[0]),
        [34, 35, 36]
    );
    Ok(())
}

/// An eager load runs one query for all the parents, with the parent's key beside each row.
pub async fn eager_loading_runs_one_query() -> laravel::Result<()> {
    let countries = Country::query().order_by(Country::id).get().await?;
    let queries = record_queries();
    take(&queries);
    Country::comments().load(&countries).await?;
    let recorded = take(&queries);
    assert_eq!(recorded.len(), 1, "{recorded:#?}");
    assert!(recorded[0].contains("laravel_through_key"), "{recorded:#?}");
    Ok(())
}

/// `testExistenceQuery`.
pub async fn existence_query() -> laravel::Result<()> {
    let countries = Country::query()
        .filter(Country::comments().exists())
        .order_by(Country::id)
        .get()
        .await?;
    assert_eq!(sorted(&countries, |country| country.id), [1, 2]);
    Ok(())
}

/// `whereHas` and `doesntHave`.
pub async fn existence_query_with_condition() -> laravel::Result<()> {
    let countries = Country::query()
        .filter(Country::comments().exists_where(Comment::id.gt(33)))
        .get()
        .await?;
    assert_eq!(sorted(&countries, |country| country.id), [2]);
    let without = Country::query()
        .filter(!Country::comments().exists())
        .get()
        .await?;
    assert_eq!(sorted(&without, |country| country.id), [3]);
    Ok(())
}

/// `testExistenceQueryWithLeadingMorphMany`.
pub async fn existence_query_with_leading_morph_many() -> laravel::Result<()> {
    let posts = Post::query().filter(Post::users().exists()).get().await?;
    assert_eq!(sorted(&posts, |post| post.id), [21, 23]);
    Ok(())
}

/// `testExistenceQueryWithTrailingMorphMany`.
pub async fn existence_query_with_trailing_morph_many() -> laravel::Result<()> {
    let users = live_users().filter(User::likes().exists()).get().await?;
    assert_eq!(sorted(&users, |user| user.id), [11]);
    Ok(())
}

/// `testExistenceQueryWithMorphedByMany`.
pub async fn existence_query_with_morphed_by_many() -> laravel::Result<()> {
    let tags = Tag::query().filter(Tag::comments().exists()).get().await?;
    assert_eq!(sorted(&tags, |tag| tag.id), [91]);
    Ok(())
}

/// `testExistenceQueryForSelfRelation`: the related model reads the parent's own table.
pub async fn existence_query_for_self_relation() -> laravel::Result<()> {
    let users = live_users().filter(User::players().exists()).get().await?;
    assert_eq!(sorted(&users, |user| user.id), [11]);
    Ok(())
}

/// `testExistenceQueryForSelfRelationWithLeadingMorphMany`.
pub async fn existence_query_for_self_relation_with_leading_morph_many() -> laravel::Result<()> {
    let posts = Post::query().filter(Post::posts().exists()).get().await?;
    assert_eq!(sorted(&posts, |post| post.id), [21, 23]);
    Ok(())
}

/// `testExistenceQueryForThroughSelfRelation`: `withCount('teamPosts')` with the parent's table
/// joined under an alias.
pub async fn count_for_through_self_relation() -> laravel::Result<()> {
    let counts: Vec<(i64, i64)> = db::table("users")
        .select(("id", User::team_posts().count().alias("team_posts_count")))
        .filter(col("users.deleted_at").is_null())
        .order_by("id")
        .get()
        .await?;
    assert_eq!(counts, [(11, 2), (12, 2), (14, 1)]);
    let users = live_users()
        .filter(User::team_posts().count().ge(2))
        .get()
        .await?;
    assert_eq!(sorted(&users, |user| user.id), [11, 12]);
    Ok(())
}

/// `testWithTrashedIntermediateAndWithCount`.
pub async fn count_with_trashed_intermediate() -> laravel::Result<()> {
    let counts: Vec<(i64, i64)> = db::table("countries")
        .select((
            "id",
            Country::comments_with_trashed_users()
                .count()
                .alias("count"),
        ))
        .order_by("id")
        .get()
        .await?;
    assert_eq!(counts, [(1, 3), (2, 3), (3, 0)]);
    Ok(())
}

/// `testWithTrashed`.
pub async fn with_trashed() -> laravel::Result<()> {
    let comment = find(Comment::query, 33).await?;
    assert!(Comment::user().get(&comment).await?.is_none());
    let user = Comment::user()
        .map(HasManyDeep::with_trashed)
        .get(&comment)
        .await?;
    assert_eq!(user.map(|user| user.id), Some(13));
    Ok(())
}

/// `testWithTrashedIntermediate`.
pub async fn with_trashed_intermediate() -> laravel::Result<()> {
    let comments = Country::comments()
        .with_trashed_columns(["users.deleted_at"])
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31, 32, 33]);
    Ok(())
}

/// `testOne`.
pub async fn one() -> laravel::Result<()> {
    let comment = Country::comments()
        .order_by(Comment::id)
        .one()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment.map(|comment| comment.id), Some(31));
    Ok(())
}

/// The lazy query is a model query: it filters, counts and paginates, as `$country->comments()`
/// (`testPaginate`, `testSimplePaginate`).
pub async fn query_paginates_and_filters() -> laravel::Result<()> {
    let country = find(Country::query, 2).await?;
    let query = Country::comments().query(&country)?;
    assert_eq!(query.count().await?, 3);
    let page = query
        .clone()
        .order_by(Comment::id)
        .paginate(2)
        .page(2)
        .await?;
    assert_eq!(page.total(), 3);
    assert_eq!(comment_ids(page.items()), [36]);
    let filtered = query
        .filter(col("comments.parent_id").is_not_null())
        .get()
        .await?;
    assert_eq!(comment_ids(&filtered), [35, 36]);
    Ok(())
}

/// `HasOneDeepTest::testLazyLoading`.
pub async fn has_one_deep_lazy_loading() -> laravel::Result<()> {
    let comment = Country::comment()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment.map(|comment| comment.id), Some(31));
    Ok(())
}

/// `HasOneDeepTest::testLazyLoadingWithDefault`: no model, where PHP's `withDefault` makes one.
pub async fn has_one_deep_lazy_loading_without_result() -> laravel::Result<()> {
    let comment = Country::comment()
        .get(&find(Country::query, 3).await?)
        .await?;
    assert!(comment.is_none());
    Ok(())
}

/// `HasOneDeepTest::testEagerLoading`.
pub async fn has_one_deep_eager_loading() -> laravel::Result<()> {
    let countries = Country::query().order_by(Country::id).get().await?;
    let comments = Country::comment()
        .load_with(&countries, |query| query.order_by(Comment::id))
        .await?;
    let ids: Vec<Option<i64>> = comments
        .iter()
        .map(|comment| comment.as_ref().map(|comment| comment.id))
        .collect();
    assert_eq!(ids, [Some(31), Some(34), None]);
    Ok(())
}

/// `CompositeKeyTest::testLazyLoadingWithLeadingKey`.
pub async fn composite_key_lazy_loading_with_leading_key() -> laravel::Result<()> {
    let projects = Employee::projects()
        .get(&find(Employee::query, 131).await?)
        .await?;
    assert_eq!(sorted(&projects, |project| project.id), [101, 102]);
    Ok(())
}

/// `CompositeKeyTest::testLazyLoadingWithIntermediateKey`.
pub async fn composite_key_lazy_loading_with_intermediate_key() -> laravel::Result<()> {
    let employees = Project::employees()
        .get(&find(Project::query, 101).await?)
        .await?;
    assert_eq!(sorted(&employees, |employee| employee.id), [131, 132]);
    Ok(())
}

/// `CompositeKeyTest::testEagerLoadingWithLeadingKey`.
pub async fn composite_key_eager_loading_with_leading_key() -> laravel::Result<()> {
    let employees = Employee::query().order_by(Employee::id).get().await?;
    let projects = Employee::projects().load(&employees).await?;
    let ids: Vec<Vec<i64>> = projects
        .iter()
        .map(|projects| sorted(projects, |project| project.id))
        .collect();
    assert_eq!(ids, [vec![101, 102], vec![101, 102], vec![103], vec![]]);
    Ok(())
}

/// `CompositeKeyTest::testEagerLoadingWithIntermediateKey`.
pub async fn composite_key_eager_loading_with_intermediate_key() -> laravel::Result<()> {
    let projects = Project::query().order_by(Project::id).get().await?;
    let employees = Project::employees().load(&projects).await?;
    let ids: Vec<Vec<i64>> = employees
        .iter()
        .map(|employees| sorted(employees, |employee| employee.id))
        .collect();
    assert_eq!(ids, [vec![131, 132], vec![131, 132], vec![133], vec![]]);
    Ok(())
}

/// `CompositeKeyTest::testExistenceQueryWithLeadingKey`.
pub async fn composite_key_existence_query_with_leading_key() -> laravel::Result<()> {
    let employees = Employee::query()
        .filter(Employee::projects().exists())
        .get()
        .await?;
    assert_eq!(sorted(&employees, |employee| employee.id), [131, 132, 133]);
    Ok(())
}

/// `CompositeKeyTest::testExistenceQueryWithIntermediateKey`.
pub async fn composite_key_existence_query_with_intermediate_key() -> laravel::Result<()> {
    let projects = Project::query()
        .filter(Project::employees().exists())
        .get()
        .await?;
    assert_eq!(sorted(&projects, |project| project.id), [101, 102, 103]);
    Ok(())
}

/// `IntermediateTableTest::testWithIntermediate`.
pub async fn with_intermediate() -> laravel::Result<()> {
    let country = find(Country::query, 1).await?;
    let relation = Country::comments()
        .order_by(Comment::id)
        .with_intermediate(Post::query)
        .with_intermediate_as(User::query, "author");
    let comments = relation.get_deep(&country).await?;
    assert_eq!(
        comments
            .iter()
            .map(|comment| comment.id)
            .collect::<Vec<_>>(),
        [31, 32]
    );
    let post = comments[0].intermediate::<Post>("post").expect("post");
    assert_eq!((post.id, post.user_id, post.published), (21, 11, true));
    assert_eq!(
        comments[0]
            .intermediate::<User>("author")
            .map(|user| user.id),
        Some(11)
    );
    assert_eq!(
        comments[1].intermediate::<Post>("post").map(|post| post.id),
        Some(22)
    );
    assert!(comments[0].intermediate::<User>("post").is_none());

    let loaded = relation.load_deep(std::slice::from_ref(&country)).await?;
    assert_eq!(
        loaded[0][1]
            .intermediate::<User>("author")
            .map(|user| user.id),
        Some(12)
    );
    Ok(())
}

/// `IntermediateTableTest::testWithPivot`: calls with the same accessor add their columns.
pub async fn with_pivot() -> laravel::Result<()> {
    let user = find(User::query, 11).await?;
    let permissions = User::permissions()
        .with_pivot("role_user", ["role_id"])
        .with_pivot("role_user", ["user_id"])
        .get_deep(&user)
        .await?;
    let pivot = permissions[0].pivot("role_user").expect("pivot");
    assert_eq!(pivot.get::<i64>("role_id")?, 61);
    assert_eq!(pivot.get::<i64>("user_id")?, 11);
    assert_eq!(pivot.columns().len(), 2);
    assert!(pivot.get::<i64>("missing").is_err());
    Ok(())
}

#[derive(Debug, Deserialize, PartialEq)]
struct RoleUser {
    role_id: i64,
}

/// `IntermediateTableTest::testWithPivotWithClass`: the pivot under another accessor, read into a
/// struct.
pub async fn with_pivot_into_struct() -> laravel::Result<()> {
    let user = find(User::query, 11).await?;
    let permissions = User::permissions()
        .with_pivot_as("role_user", ["role_id"], "pivot")
        .load_deep(&[user])
        .await?;
    let pivot = permissions[0][0].pivot("pivot").expect("pivot");
    assert_eq!(pivot.deserialize::<RoleUser>()?, RoleUser { role_id: 61 });
    assert!(permissions[0][0].pivot("role_user").is_none());
    Ok(())
}

/// A pivot or intermediate model the relation doesn't pass through fails the query.
pub async fn intermediate_table_errors() -> laravel::Result<()> {
    let country = find(Country::query, 1).await?;
    let error = Country::comments()
        .with_pivot("role_user", ["role_id"])
        .get_deep(&country)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("role_user"), "{error}");
    let error = Country::comments()
        .with_intermediate(Role::query)
        .get_deep(&country)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Role"), "{error}");
    Ok(())
}

/// `ConcatenationTest::testHasManyDeep`.
pub async fn concatenation() -> laravel::Result<()> {
    let comments = Country::comments_from_relations()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31, 32]);
    Ok(())
}

/// `ConcatenationTest::testWithBelongsToMany`.
pub async fn concatenation_with_belongs_to_many() -> laravel::Result<()> {
    let permissions = User::permissions_from_relations()
        .get(&find(User::query, 11).await?)
        .await?;
    assert_eq!(sorted(&permissions, |permission| permission.id), [71]);
    Ok(())
}

/// `ConcatenationTest::testWithMorphManyAndBelongsTo`.
pub async fn concatenation_with_morph_many_and_belongs_to() -> laravel::Result<()> {
    let users = Post::users_from_relations()
        .get(&find(Post::query, 21).await?)
        .await?;
    assert_eq!(sorted(&users, |user| user.id), [11]);
    Ok(())
}

/// `ConcatenationTest::testWithMorphToMany`.
pub async fn concatenation_with_morph_to_many() -> laravel::Result<()> {
    let tags = User::tags_from_relations()
        .get(&find(User::query, 11).await?)
        .await?;
    assert_eq!(sorted(&tags, |tag| tag.id), [91]);
    Ok(())
}

/// `ConcatenationTest::testWithMorphedByMany`.
pub async fn concatenation_with_morphed_by_many() -> laravel::Result<()> {
    let comments = Tag::comments_from_relations()
        .get(&find(Tag::query, 91).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31]);
    Ok(())
}

/// `ConcatenationTest::testWithHasManyDeepWithPivot`.
pub async fn concatenation_with_deep_relation() -> laravel::Result<()> {
    let permissions = Country::permissions_from_relations()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(sorted(&permissions, |permission| permission.id), [71]);
    Ok(())
}

/// `ConcatenationTest::testWithAlias`.
pub async fn concatenation_with_alias() -> laravel::Result<()> {
    let comments = Post::comment_replies_from_relations()
        .get(&find(Post::query, 24).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [35, 36]);
    Ok(())
}

/// `ConcatenationTest::testWithConstraints`.
pub async fn concatenation_with_constraints() -> laravel::Result<()> {
    let comments = Country::comments_from_relations_with_constraints()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31]);
    Ok(())
}

/// `ConcatenationTest::testWithTrashedFinalRelatedModel`.
pub async fn concatenation_with_trashed_final_related_model() -> laravel::Result<()> {
    let comments = Country::comments_from_relations_with_trashed_final_related_model()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31, 32, 37]);
    Ok(())
}

/// `ConcatenationTest::testWithTrashedParents` and `testWithTrashedIntermediateDeepModel`.
pub async fn concatenation_with_trashed_parents() -> laravel::Result<()> {
    let comments = Country::comments_from_relations_with_trashed_parents()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31, 32, 33]);
    let comments = FromRelations::new(Country::query)
        .deep(&Country::comments_with_trashed_users())
        .has_many_deep()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31, 32, 33]);
    Ok(())
}

/// `ConcatenationTest::testLeadingCompositeKey` and `testIntermediateCompositeKey`.
pub async fn concatenation_with_composite_keys() -> laravel::Result<()> {
    let projects = Employee::projects_from_relations()
        .get(&find(Employee::query, 131).await?)
        .await?;
    assert_eq!(sorted(&projects, |project| project.id), [101, 102]);
    let employees = Project::employees_from_relations()
        .get(&find(Project::query, 101).await?)
        .await?;
    assert_eq!(sorted(&employees, |employee| employee.id), [131, 132]);
    Ok(())
}

/// `ConcatenationTest::testHasOneDeep` and `testHasOneDeepWithConstraints`.
pub async fn concatenation_has_one_deep() -> laravel::Result<()> {
    let country = find(Country::query, 1).await?;
    let comment = Country::comment_from_relations()
        .map(|relation| relation.order_by(Comment::id))
        .get(&country)
        .await?;
    assert_eq!(comment.map(|comment| comment.id), Some(31));
    let comment = Country::comment_from_relations_with_constraints()
        .get(&country)
        .await?;
    assert_eq!(comment.map(|comment| comment.id), Some(31));
    Ok(())
}

/// Two deep relations joined end to end, the first's related model becoming an intermediate
/// table, with a relation that has no intermediate table at all.
pub async fn concat_deep_relations() -> laravel::Result<()> {
    let posts = HasManyDeep::<Country, Post>::new(Post::query, [users()]);
    let comments = HasManyDeep::<Post, Comment>::new(Comment::query, []).soft_deletes();
    let country_comments = posts.concat(&comments);
    let comments = country_comments
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31, 32]);
    let countries = Country::query().order_by(Country::id).get().await?;
    let loaded = country_comments.load(&countries).await?;
    assert_eq!(comment_ids(&loaded[1]), [34, 35, 36]);
    Ok(())
}

/// `ReversingTest::testHasManyDeep`.
pub async fn reversing_has_many_deep() -> laravel::Result<()> {
    let tags = Comment::tags()
        .get(&find(Comment::query, 31).await?)
        .await?;
    assert_eq!(sorted(&tags, |tag| tag.id), [91]);
    Ok(())
}

/// `ReversingTest::testHasOneDeep`.
pub async fn reversing_has_one_deep() -> laravel::Result<()> {
    let country = Comment::country()
        .get(&find(Comment::query, 31).await?)
        .await?;
    assert_eq!(country.map(|country| country.id), Some(1));
    let comments = Comment::query().order_by(Comment::id).get().await?;
    let countries = Comment::country().load(&comments).await?;
    let ids: Vec<Option<i64>> = countries
        .iter()
        .map(|country| country.as_ref().map(|country| country.id))
        .collect();
    // Comment 33's user and comment 37 are soft-deleted on the way.
    assert_eq!(
        ids,
        [Some(1), Some(1), None, Some(2), Some(2), Some(2), Some(1)]
    );
    Ok(())
}

/// `ReversingTest::testAlias`.
pub async fn reversing_with_alias() -> laravel::Result<()> {
    let post = Comment::root_post()
        .get(&find(Comment::query, 36).await?)
        .await?;
    assert_eq!(post.map(|post| post.id), Some(24));
    Ok(())
}

/// `ReversingTest::testPivotAlias`.
pub async fn reversing_with_pivot_alias() -> laravel::Result<()> {
    let countries = Permission::countries()
        .get(&find(Permission::query, 71).await?)
        .await?;
    assert_eq!(sorted(&countries, |country| country.id), [1]);
    Ok(())
}

/// `ConcatenationTest::testWithCustomThroughTable` and `ReversingTest::testCustomThroughTable`.
pub async fn custom_through_table() -> laravel::Result<()> {
    db::default_connection()?
        .schema()
        .rename("users", "my_users")
        .await?;
    let comments = Country::comments_from_relations_with_custom_through_table()
        .get(&find(Country::query, 1).await?)
        .await?;
    assert_eq!(comment_ids(&comments), [31, 32]);
    let country = Comment::country_with_custom_through_table()
        .get(&find(Comment::query, 31).await?)
        .await?;
    assert_eq!(country.map(|country| country.id), Some(1));
    db::default_connection()?
        .schema()
        .rename("my_users", "users")
        .await?;
    Ok(())
}

/// Keys the conventions can't give, or that don't fit each other, fail the query.
pub async fn unresolvable_keys_fail() -> laravel::Result<()> {
    let country = find(Country::query, 1).await?;
    let pivots = HasManyDeep::<Country, Permission>::new(
        Permission::query,
        [users(), Through::table("a"), Through::table("b")],
    );
    let error = pivots.get(&country).await.unwrap_err();
    assert!(error.to_string().contains("`a` and `b`"), "{error}");

    let mismatched =
        HasManyDeep::<Employee, Project>::new(Project::query, [Through::model::<Task>()])
            .foreign_keys([
                Key::from(CompositeKey::new(["team_id", "work_stream_id"])),
                "id".into(),
            ])
            .local_keys(["team_id", "project_id"]);
    let employee = find(Employee::query, 131).await?;
    assert!(mismatched.get(&employee).await.is_err());
    assert!(mismatched.load(&[employee]).await.is_err());

    let morph_on_pivot =
        HasManyDeep::<Country, Comment>::new(Comment::query, [Through::table("taggables")])
            .foreign_keys([Key::Default, Key::morph("x_type", "x_id")]);
    assert!(morph_on_pivot.get(&country).await.is_err());
    Ok(())
}

/// Comments that answer `comment`: a relation without intermediate tables whose key,
/// `comments.parent_id`, is `NULL` on most rows.
fn replies() -> HasManyDeep<Comment, Comment> {
    HasManyDeep::new(Comment::query, []).foreign_keys(["parent_id"])
}

/// `!exists()` (`doesntHave`) keeps the parents without related rows when the first hop's key
/// holds `NULL`s.
pub async fn existence_negated_with_null_keys() -> laravel::Result<()> {
    let answered = Comment::query().filter(replies().exists()).get().await?;
    assert_eq!(comment_ids(&answered), [34, 35]);
    let unanswered = Comment::query().filter(!replies().exists()).get().await?;
    assert_eq!(comment_ids(&unanswered), [31, 32, 33, 36, 37]);
    Ok(())
}

/// A count of an ordered relation leaves the order out of its subquery, which PostgreSQL rejects
/// in an aggregate.
pub async fn count_of_ordered_relation() -> laravel::Result<()> {
    let countries = Country::query()
        .filter(
            Country::comments()
                .order_by(Comment::id.desc())
                .count()
                .ge(1),
        )
        .get()
        .await?;
    assert_eq!(sorted(&countries, |country| country.id), [1, 2]);
    Ok(())
}

/// A correlated subquery can't tell the parent from a table of the same name, so `count` refuses
/// such a relation instead of counting every parent's rows.
pub async fn count_through_parent_table_fails() -> laravel::Result<()> {
    let panic = std::panic::catch_unwind(|| User::players().count()).unwrap_err();
    let message = panic.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(message.contains("`users`"), "{message}");
    Ok(())
}

/// Composite keys without columns, which would join on nothing, fail the query.
pub async fn empty_composite_keys_fail() -> laravel::Result<()> {
    let empty = || Key::from(CompositeKey::new(Vec::<String>::new()));
    let employee = find(Employee::query, 131).await?;
    let first = HasManyDeep::<Employee, Project>::new(Project::query, [Through::model::<Task>()])
        .foreign_keys([empty(), "id".into()])
        .local_keys([empty(), "project_id".into()]);
    let error = first.get(&employee).await.unwrap_err();
    assert!(error.to_string().contains("no columns"), "{error}");
    let project = find(Project::query, 101).await?;
    let second = Project::employees()
        .foreign_keys([Key::Default, empty()])
        .local_keys([Key::Default, empty()]);
    let error = second.get(&project).await.unwrap_err();
    assert!(error.to_string().contains("no columns"), "{error}");
    Ok(())
}

/// Only intermediate tables take an alias: an aliased related table fails with an error naming
/// it.
pub async fn alias_on_related_table_fails() -> laravel::Result<()> {
    let relation = laravel_has_many_deep::FromRelations::new(Post::query)
        .has_many(Comment::query)
        .alias("c")
        .has_many_deep();
    let error = relation
        .get(&find(Post::query, 21).await?)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("`comments`"), "{error}");
    Ok(())
}

/// `connection` runs the relation's queries on the named connection.
pub async fn connection_is_used() -> laravel::Result<()> {
    let country = find(Country::query, 1).await?;
    let relation = Country::comments().connection("missing");
    assert!(relation.get(&country).await.is_err());
    assert!(relation.load(std::slice::from_ref(&country)).await.is_err());
    let intermediates = Country::comments()
        .with_intermediate(Post::query)
        .connection("missing");
    assert!(intermediates.get_deep(&country).await.is_err());
    Ok(())
}

/// `with_intermediate` of a model read from another table than its query's fails rather than
/// load other rows.
pub async fn intermediate_from_other_table_fails() -> laravel::Result<()> {
    let relation =
        Country::comments_from_relations_with_custom_through_table().with_intermediate(User::query);
    let error = relation
        .get_deep(&find(Country::query, 1).await?)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("`my_users`"), "{error}");
    Ok(())
}

/// `HasOneDeep::get_deep` reads one row, with its intermediate model.
pub async fn has_one_deep_get_deep() -> laravel::Result<()> {
    let country = find(Country::query, 1).await?;
    let first = Country::comments()
        .order_by(Comment::id)
        .with_intermediate(Post::query)
        .one()
        .get_deep(&country)
        .await?
        .expect("country 1 has comments");
    assert_eq!(first.id, 31);
    assert_eq!(
        first.intermediate::<Post>("post").map(|post| post.id),
        Some(21)
    );
    let queries = record_queries();
    take(&queries);
    Country::comments().one().get_deep(&country).await?;
    let recorded = take(&queries);
    assert!(
        recorded[0].contains("laravel_through_key") && recorded[0].to_lowercase().contains("limit"),
        "{recorded:#?}"
    );
    Ok(())
}

/// Pivot columns of other types than integers and text read as their text or JSON.
pub async fn with_pivot_of_typed_columns() -> laravel::Result<()> {
    let permissions = User::permissions()
        .with_pivot("role_user", ["expires_at", "weight", "meta"])
        .get_deep(&find(User::query, 11).await?)
        .await?;
    let pivot = permissions[0].pivot("role_user").expect("pivot");
    let expires_at: String = pivot.get("expires_at")?;
    assert!(expires_at.starts_with("2026-12-31"), "{expires_at}");
    let weight = pivot.get::<serde_json::Value>("weight")?.to_string();
    assert_eq!(
        weight.trim_matches('"').parse::<f64>().ok(),
        Some(1.5),
        "{weight}"
    );
    let meta = match pivot.get::<serde_json::Value>("meta")? {
        // SQLite keeps JSON as text.
        serde_json::Value::String(text) => serde_json::from_str(&text)?,
        value => value,
    };
    assert_eq!(meta, serde_json::json!({"level": 2}));
    Ok(())
}

/// A column of the related model that looks like a `with_pivot` alias is no pivot column.
pub async fn pivot_like_column_is_ignored() -> laravel::Result<()> {
    let permissions = Country::permissions()
        .with_pivot("role_user", ["role_id"])
        .get_deep(&find(Country::query, 1).await?)
        .await?;
    let pivot = permissions[0].pivot("role_user").expect("pivot");
    assert_eq!(pivot.columns().len(), 1);
    assert_eq!(pivot.get::<i64>("role_id")?, 61);
    Ok(())
}

/// A composite key's eager load of more parents than one expression can hold.
pub async fn composite_eager_loading_of_many_parents() -> laravel::Result<()> {
    let employee = find(Employee::query, 131).await?;
    let mut employees = vec![employee.clone()];
    for shift in 1..=1000 {
        let mut other = employee.clone();
        other.team_id += 1000 + shift;
        employees.push(other);
    }
    let projects = Employee::projects().load(&employees).await?;
    assert_eq!(projects.len(), 1001);
    assert_eq!(sorted(&projects[0], |project| project.id), [101, 102]);
    assert!(projects[1..].iter().all(Vec::is_empty));
    Ok(())
}

/// Intermediate models with uuid keys, which PostgreSQL compares as `uuid`, not text.
pub async fn intermediate_with_uuid_key() -> laravel::Result<()> {
    let items = Country::locker_items()
        .with_intermediate(Locker::query)
        .get_deep(&find(Country::query, 1).await?)
        .await?;
    let mut lockers: Vec<(i64, String)> = items
        .iter()
        .map(|item| {
            let locker = item.intermediate::<Locker>("locker").expect("locker");
            (item.id, locker.id.to_string())
        })
        .collect();
    lockers.sort();
    assert_eq!(
        lockers,
        [(151, LOCKERS[0].to_owned()), (152, LOCKERS[1].to_owned())]
    );
    Ok(())
}

/// Far parent, intermediate and foreign keys that are ULIDs, which laravel-rust binds and
/// stores in lowercase: written from uppercase text, they match in `get` and `query` (the
/// database compares them), in `get_deep` and `load` (grouped by the lowercase key, with their
/// intermediate models) and in `exists`.
pub async fn ulid_keys() -> laravel::Result<()> {
    let shelves: [Ulid; 3] = [
        "01JFK3Z8N4C5V6B7M8Q9R0S1T2".parse()?,
        "01JFK3Z8N4C5V6B7M8Q9R0S1T3".parse()?,
        "01JFK3Z8N4C5V6B7M8Q9R0S1T4".parse()?,
    ];
    let bins: [Ulid; 3] = [
        "01JFK40000AAAAAAAAAAAAAAA1".parse()?,
        "01JFK40000AAAAAAAAAAAAAAA2".parse()?,
        "01JFK40000AAAAAAAAAAAAAAA3".parse()?,
    ];
    for shelf in shelves {
        db::table("shelves")
            .insert(db::Values::new().set("id", shelf))
            .await?;
    }
    for (bin, shelf) in [
        (bins[0], shelves[0]),
        (bins[1], shelves[0]),
        (bins[2], shelves[1]),
    ] {
        db::table("bins")
            .insert(db::Values::new().set("id", bin).set("shelf_id", shelf))
            .await?;
    }
    for (id, bin) in [(171, bins[0]), (172, bins[1]), (173, bins[2])] {
        db::table("bin_items")
            .insert(db::Values::new().set("id", id).set("bin_id", bin))
            .await?;
    }

    let first = Shelf::query().find_or_fail(shelves[0]).await?;
    assert_eq!(first.id.to_string(), "01jfk3z8n4c5v6b7m8q9r0s1t2");
    let lazy = Shelf::bin_items().get(&first).await?;
    assert_eq!(sorted(&lazy, |item| item.id), [171, 172]);
    let queried = Shelf::bin_items().query(&first)?.get().await?;
    assert_eq!(sorted(&queried, |item| item.id), [171, 172]);
    let items = Shelf::bin_items()
        .with_intermediate(Bin::query)
        .get_deep(&first)
        .await?;
    let mut read: Vec<(i64, String)> = items
        .iter()
        .map(|item| {
            let bin = item.intermediate::<Bin>("bin").expect("bin");
            (item.id, bin.id.to_string())
        })
        .collect();
    read.sort();
    assert_eq!(
        read,
        [(171, bins[0].to_string()), (172, bins[1].to_string())]
    );

    let mut parents = Shelf::query().get().await?;
    parents.sort_by_key(|shelf| shelf.id.to_string());
    let loaded = Shelf::bin_items().load(&parents).await?;
    let loaded: Vec<Vec<i64>> = loaded
        .iter()
        .map(|items| sorted(items, |item| item.id))
        .collect();
    assert_eq!(loaded, [vec![171, 172], vec![173], vec![]]);

    let mut stocked: Vec<String> = Shelf::query()
        .filter(Shelf::bin_items().exists())
        .get()
        .await?
        .iter()
        .map(|shelf| shelf.id.to_string())
        .collect();
    stocked.sort();
    assert_eq!(stocked, [shelves[0].to_string(), shelves[1].to_string()]);
    Ok(())
}

/// ULID keys that laravel-rust 0.3 stored in uppercase. MySQL compares them without case, so
/// the lowercase keys laravel-rust binds since 0.4 still find the rows, and eager loads give the rows
/// and their intermediate models to their parents, as laravel-rust's own relations do.
/// PostgreSQL and SQLite compare text by case and don't find them: there laravel-rust's upgrade
/// guide asks to lowercase the stored keys.
pub async fn uppercase_ulid_rows() -> laravel::Result<()> {
    if !matches!(
        db::default_connection()?.driver(),
        db::Driver::MySql | db::Driver::MariaDb
    ) {
        return Ok(());
    }
    let shelves = ["01JFK5000000000000000000S1", "01JFK5000000000000000000S2"];
    let bins = ["01JFK5000000000000000000B1", "01JFK5000000000000000000B2"];
    for shelf in shelves {
        db::table("shelves")
            .insert(db::Values::new().set("id", shelf))
            .await?;
    }
    for (bin, shelf) in bins.into_iter().zip(shelves) {
        db::table("bins")
            .insert(db::Values::new().set("id", bin).set("shelf_id", shelf))
            .await?;
    }
    for (id, bin) in [(181, bins[0]), (182, bins[1])] {
        db::table("bin_items")
            .insert(db::Values::new().set("id", id).set("bin_id", bin))
            .await?;
    }

    let mut parents = Shelf::query()
        .filter(Shelf::id.is_in([shelves[0].parse::<Ulid>()?, shelves[1].parse::<Ulid>()?]))
        .get()
        .await?;
    parents.sort_by_key(|shelf| shelf.id.to_string());
    let loaded = Shelf::bin_items().load(&parents).await?;
    let loaded: Vec<Vec<i64>> = loaded
        .iter()
        .map(|items| sorted(items, |item| item.id))
        .collect();
    assert_eq!(loaded, [vec![181], vec![182]]);

    let items = Shelf::bin_items()
        .with_intermediate(Bin::query)
        .get_deep(&parents[0])
        .await?;
    let bin = items[0].intermediate::<Bin>("bin").expect("bin");
    assert_eq!(bin.id.to_string(), bins[0].to_lowercase());
    Ok(())
}

/// String keys that only look like ULIDs match by their exact text: a related row whose
/// intermediate model the query function leaves out gets none, not the model whose key is the
/// same text in lowercase. MySQL's collation can't hold both keys in one unique column.
pub async fn case_distinct_string_keys() -> laravel::Result<()> {
    const UPPERCASE: &str = "01JFK3Z8N4C5V6B7M8Q9R0S1T2";
    const LOWERCASE: &str = "01jfk3z8n4c5v6b7m8q9r0s1t2";
    if matches!(
        db::default_connection()?.driver(),
        db::Driver::MySql | db::Driver::MariaDb
    ) {
        return Ok(());
    }
    db::table("cabinets")
        .insert(db::Values::new().set("id", 1))
        .await?;
    for drawer in [UPPERCASE, LOWERCASE] {
        db::table("drawers")
            .insert(db::Values::new().set("id", drawer).set("cabinet_id", 1))
            .await?;
    }
    for (id, drawer) in [(191, UPPERCASE), (192, LOWERCASE)] {
        db::table("drawer_items")
            .insert(db::Values::new().set("id", id).set("drawer_id", drawer))
            .await?;
    }

    let cabinet = find(Cabinet::query, 1).await?;
    let mut items: Vec<(i64, Option<String>)> = Cabinet::drawer_items()
        .with_intermediate(|| Drawer::query().filter(Drawer::id.ne(UPPERCASE)))
        .get_deep(&cabinet)
        .await?
        .iter()
        .map(|item| {
            let drawer = item.intermediate::<Drawer>("drawer");
            (item.id, drawer.map(|drawer| drawer.id.clone()))
        })
        .collect();
    items.sort();
    assert_eq!(items, [(191, None), (192, Some(LOWERCASE.to_owned()))]);
    Ok(())
}

/// The relation's connection reaches the intermediate models' query, over the connection their
/// query function names.
pub async fn connection_reaches_intermediates() -> laravel::Result<()> {
    let connection = db::default_connection()?.name().to_owned();
    let comments = Country::comments()
        .with_intermediate(|| Post::query().connection("missing"))
        .connection(connection)
        .get_deep(&find(Country::query, 1).await?)
        .await?;
    assert!(!comments.is_empty());
    assert!(
        comments
            .iter()
            .all(|comment| comment.intermediate::<Post>("post").is_some())
    );
    Ok(())
}

/// Relations on two connections joined together fail their queries.
pub async fn conflicting_connections_fail() -> laravel::Result<()> {
    let country = find(Country::query, 1).await?;
    let posts = HasManyDeep::<Country, Post>::new(Post::query, [users()]).connection("first");
    let comments = HasManyDeep::<Post, Comment>::new(Comment::query, []).connection("second");
    let error = posts.concat(&comments).get(&country).await.unwrap_err();
    assert!(
        error.to_string().contains("`first` and `second`"),
        "{error}"
    );
    let chained = laravel_has_many_deep::FromRelations::new(Country::query)
        .deep(&posts)
        .deep(&comments)
        .has_many_deep();
    assert!(chained.get(&country).await.is_err());
    // A subquery runs on the outer query's connection, so `exists` and `count` don't panic.
    let joined = posts.concat(&comments);
    let countries = Country::query()
        .filter(joined.exists())
        .filter(joined.count().ge(1))
        .get()
        .await?;
    assert_eq!(sorted(&countries, |country| country.id), [1, 2]);
    Ok(())
}

/// The relation runs on the connection its intermediate and related models declare, which must
/// agree, else on its parent model's; `connection` overrides them.
pub async fn declared_connections_are_used() -> laravel::Result<()> {
    let country = find(Country::query, 1).await?;
    let default = db::default_connection()?.name().to_owned();
    let expected = comment_ids(&Country::comments().get(&country).await?);
    let keys = ["country_id", "user_id", "post_id"];
    let through_missing = || {
        HasManyDeep::<Country, Comment>::new(
            Comment::query,
            [users(), Through::model::<MissingPost>()],
        )
        .foreign_keys(keys)
        .soft_deletes()
    };
    // An intermediate model's connection reaches the related rows and the intermediate models.
    let error = through_missing().get(&country).await.unwrap_err();
    assert!(error.to_string().contains("missing"), "{error}");
    let intermediates = through_missing().with_intermediate(MissingPost::query);
    assert!(intermediates.get_deep(&country).await.is_err());
    let comments = intermediates
        .connection(default.clone())
        .get_deep(&country)
        .await?;
    assert_eq!(sorted(&comments, |comment| comment.id), expected);
    assert!(comments.iter().all(|comment| {
        comment
            .intermediate::<MissingPost>("missing_post")
            .is_some()
    }));
    // Models that declare different connections fail, until `connection` names one.
    let conflict = HasManyDeep::<Country, OtherComment>::new(
        OtherComment::query,
        [users(), Through::model::<MissingPost>()],
    )
    .foreign_keys(keys);
    let error = conflict.get(&country).await.unwrap_err();
    assert!(
        error.to_string().contains("`missing` and `other`"),
        "{error}"
    );
    assert_eq!(
        conflict
            .connection(default.clone())
            .get(&country)
            .await?
            .len(),
        expected.len() + 1,
        "the soft-deleted comment is read without `soft_deletes`"
    );
    // The related model's connection wins over the parent's.
    let parent = MissingCountry::query()
        .connection(default.clone())
        .find_or_fail(1)
        .await?;
    let related_other = HasManyDeep::<MissingCountry, OtherComment>::new(
        OtherComment::query,
        [users(), Through::model::<Post>()],
    )
    .foreign_keys(keys);
    let error = related_other.get(&parent).await.unwrap_err();
    assert!(error.to_string().contains("other"), "{error}");
    // Without declarations below it, the parent's connection is used.
    let from_parent = HasManyDeep::<MissingCountry, Comment>::new(
        Comment::query,
        [users(), Through::model::<Post>()],
    )
    .foreign_keys(keys)
    .soft_deletes();
    let error = from_parent.get(&parent).await.unwrap_err();
    assert!(error.to_string().contains("missing"), "{error}");
    let comments = from_parent.connection(default).get(&parent).await?;
    assert_eq!(comment_ids(&comments), expected);
    // `exists` and `count` run as subqueries on the outer query's connection.
    let countries = Country::query()
        .filter(through_missing().exists())
        .filter(through_missing().count().ge(1))
        .get()
        .await?;
    assert_eq!(sorted(&countries, |country| country.id), [1, 2]);
    Ok(())
}

/// A related model reached through more intermediate models than one query reads loads them
/// once, not once per batch.
pub async fn intermediates_of_one_related_model_read_once() -> laravel::Result<()> {
    let users: Vec<Values> = (1000..=2000)
        .map(|id| {
            Values::new()
                .set("id", id)
                .set("country_id", 1)
                .set("team_id", 0)
        })
        .collect();
    db::table("users").insert(users).await?;
    let post = find(Post::query, 21).await?;
    let posts: Vec<Post> = (1000..=2000)
        .map(|user_id| {
            let mut other = post.clone();
            other.user_id = user_id;
            other
        })
        .collect();
    let country = HasManyDeep::<Post, Country>::new(Country::query, [Through::model::<User>()])
        .foreign_keys(["id", "id"])
        .local_keys(["user_id", "country_id"])
        .with_intermediate(User::query);
    let queries = record_queries();
    take(&queries);
    let countries = country.load_deep(&posts).await;
    let recorded = take(&queries);
    db::table("users")
        .filter(col("id").ge(1000))
        .delete()
        .await?;
    let countries = countries?;
    assert!(countries.iter().zip(&posts).all(|(countries, post)| {
        countries.len() == 1
            && countries[0]
                .intermediate::<User>("user")
                .map(|user| user.id)
                == Some(post.user_id)
    }));
    let intermediate = recorded
        .iter()
        .filter(|sql| !sql.contains("laravel_through_key"))
        .count();
    assert_eq!(intermediate, 1, "{recorded:#?}");
    Ok(())
}

/// MySQL's unsigned keys above `i64::MAX` match their related rows in an eager load. Only MySQL
/// has unsigned columns that hold them.
pub async fn unsigned_keys_above_i64() -> laravel::Result<()> {
    if !matches!(
        db::default_connection()?.driver(),
        db::Driver::MySql | db::Driver::MariaDb
    ) {
        return Ok(());
    }
    let key = u64::try_from(i64::MAX)? + 1;
    db::table("vaults")
        .insert(db::Values::new().set("id", key))
        .await?;
    db::table("vault_items")
        .insert(db::Values::new().set("id", 161).set("vault_id", key))
        .await?;
    let vaults = Vault::query().get().await?;
    let items = HasManyDeep::<Vault, VaultItem>::new(VaultItem::query, [])
        .load(&vaults)
        .await?;
    assert_eq!(sorted(&items[0], |item| item.id), [161]);
    Ok(())
}

/// Intermediate models of a relation whose clauses name a table that only the query function
/// joins, read once however many related rows share them.
pub async fn intermediates_of_joined_query_function() -> laravel::Result<()> {
    let liked = HasManyDeep::<Country, Comment>::new(
        || Comment::query().join("likes", col("likes.likeable_id").eq(col("comments.id"))),
        [users(), Through::model::<Post>()],
    )
    .filter(col("likes.likeable_type").eq("comment"))
    .with_intermediate(Post::query);
    let country = find(Country::query, 1).await?;
    let queries = record_queries();
    take(&queries);
    let comments = liked.get_deep(&country).await?;
    let recorded = take(&queries);
    let mut posts: Vec<(i64, Option<i64>)> = comments
        .iter()
        .map(|comment| {
            (
                comment.id,
                comment.intermediate::<Post>("post").map(|post| post.id),
            )
        })
        .collect();
    posts.sort_unstable();
    assert_eq!(posts, [(31, Some(21)), (32, Some(22))]);
    assert_eq!(recorded.len(), 2, "{recorded:#?}");
    Ok(())
}

/// The crate only reads: laravel-rust 0.5 repeats a statement whose connection drops, and a
/// repeated read changes nothing.
pub async fn relations_only_read() -> laravel::Result<()> {
    let countries = Country::query().order_by(Country::id).get().await?;
    let comments = Country::comments()
        .with_intermediate(Post::query)
        .with_pivot("posts", ["published"]);
    let queries = record_queries();
    take(&queries);
    comments.get(&countries[0]).await?;
    comments.get_deep(&countries[0]).await?;
    comments.load(&countries).await?;
    comments.load_deep(&countries).await?;
    comments.load_where(&countries, Comment::id.gt(31)).await?;
    Country::comment().get(&countries[0]).await?;
    Country::comment().get_deep(&countries[0]).await?;
    Country::comment().load(&countries).await?;
    Country::query()
        .filter(comments.exists() & comments.count().ge(1))
        .get()
        .await?;
    let recorded = take(&queries);
    // One each, and one more for the intermediate models of `get_deep` and the three loads.
    assert_eq!(recorded.len(), 13, "{recorded:#?}");
    assert!(
        recorded.iter().all(|sql| sql.starts_with("select ")),
        "{recorded:#?}"
    );
    Ok(())
}

const WINE: &str = "Napa Valley wineries";
const RUST: &str = "Rust web framework";
const DIMENSIONS: usize = 8;

/// A chapter of a post, with the embedding of its text.
#[model]
pub struct Chapter {
    pub id: i64,
    pub post_id: i64,
    pub embedding: Vector,
}

/// Country -> users -> posts -> chapters.
fn chapters() -> HasManyDeep<Country, Chapter> {
    HasManyDeep::new(Chapter::query, [users(), Through::model::<Post>()])
}

/// The `chapters` table with pgvector, a chapter about wine or Rust in each post, and the fake that
/// embeds the texts of the searches.
async fn embedded_chapters() -> laravel::Result<ai::EmbeddingsFake> {
    let connection = db::default_connection()?;
    for sql in [
        "create extension if not exists vector",
        "create table chapters (id bigint primary key, post_id bigint not null, \
         embedding vector(8) not null)",
    ] {
        connection.query(sql).unprepared().await?;
    }
    let chapter = |id: i64, post: i64, text: &str| {
        let embedding = Vector::from(ai::fake_embedding_for(text, DIMENSIONS).to_vec());
        values! { id: id, post_id: post, embedding: db::vector(embedding) }
    };
    // Posts 21 and 22 are of country 1, 24 of country 2, and 23 of a deleted user.
    db::table("chapters")
        .insert([
            chapter(171, 21, WINE),
            chapter(172, 22, RUST),
            chapter(173, 23, WINE),
            chapter(174, 24, RUST),
        ])
        .await?;
    Ok(ai::fake_embeddings().reply_with(|request| {
        request
            .texts()
            .into_iter()
            .map(|text| ai::fake_embedding_for(text, DIMENSIONS))
            .collect::<Vec<_>>()
    }))
}

/// laravel-rust 0.5 keeps a text given to `similar_to` or `cosine_distance` out of the SQL and its
/// bindings until the query runs. It must reach the database from every query of a relation, in
/// its place among the other bindings. Only PostgreSQL has vectors here, with pgvector.
pub async fn searches_by_text() -> laravel::Result<()> {
    if db::default_connection()?.driver() != db::Driver::Postgres {
        return Ok(());
    }
    let fake = embedded_chapters().await?;
    let ids = |chapters: &[Chapter]| sorted(chapters, |chapter| chapter.id);
    let per_country = |loaded: &[Vec<Chapter>]| loaded.iter().map(|c| ids(c)).collect::<Vec<_>>();
    let about = |text: &str| Chapter::embedding.cosine_distance(text).le(0.1);
    let countries = Country::query().order_by(Country::id).get().await?;

    for (text, first, second) in [(WINE, vec![171], vec![]), (RUST, vec![172], vec![174])] {
        let expected = [first.clone(), second, vec![]];
        // Lazy, with the text after the parent's key among the bindings.
        let found = chapters()
            .query(&countries[0])?
            .similar_to(Chapter::embedding, text, 0.9)
            .get()
            .await?;
        assert_eq!(ids(&found), first, "query: {text}");
        // Eager, with the text before the parents' keys.
        let loaded = chapters()
            .load_with(&countries, |query| {
                query.similar_to(Chapter::embedding, text, 0.9)
            })
            .await?;
        assert_eq!(per_country(&loaded), expected, "load_with: {text}");
        let loaded = chapters().load_where(&countries, about(text)).await?;
        assert_eq!(per_country(&loaded), expected, "load_where: {text}");
        // In the relation's own definition, with the intermediate models' second query.
        let defined = chapters().filter(about(text));
        assert_eq!(
            ids(&defined.get(&countries[0]).await?),
            first,
            "get: {text}"
        );
        let deep = defined
            .clone()
            .with_intermediate(Post::query)
            .load_deep(&countries)
            .await?;
        let posts: Vec<Option<i64>> = deep[0]
            .iter()
            .map(|chapter| chapter.intermediate::<Post>("post").map(|post| post.id))
            .collect();
        assert_eq!(posts, [Some(first[0] - 150)], "load_deep: {text}");
        // In subqueries of the parent's query, between other bindings.
        let having: Vec<i64> = expected
            .iter()
            .zip(1..)
            .filter_map(|(found, id)| (!found.is_empty()).then_some(id))
            .collect();
        for condition in [
            defined.exists(),
            chapters().exists_where(about(text)),
            defined.count().ge(1),
            chapters().count_where(about(text)).ge(1),
        ] {
            let found = Country::query()
                .filter(Country::id.gt(0))
                .filter(condition)
                .filter(Country::id.lt(100))
                .get()
                .await?;
            assert_eq!(sorted(&found, |country| country.id), having, "{text}");
        }
    }

    // Two texts in one query, each in its place: the search orders by one and filters by another.
    let nearest = chapters()
        .query(&countries[0])?
        .filter(about(WINE) | about(RUST))
        .order_by(Chapter::embedding.cosine_distance(RUST))
        .get()
        .await?;
    let nearest: Vec<i64> = nearest.iter().map(|chapter| chapter.id).collect();
    assert_eq!(nearest, [172, 171]);
    let one = chapters()
        .order_by(Chapter::embedding.cosine_distance(RUST))
        .one();
    assert_eq!(one.get(&countries[0]).await?.map(|c| c.id), Some(172));

    // Building a relation or its conditions embeds nothing. The text is a new one: the framework
    // caches the others' embeddings.
    let unused = "Never searched";
    let _ = chapters().filter(about(unused)).exists();
    let _ = chapters().query(&countries[0])?.filter(about(unused));
    fake.assert_generated(|request| request.contains(WINE));
    fake.assert_not_generated(|request| request.contains(unused));
    Ok(())
}
