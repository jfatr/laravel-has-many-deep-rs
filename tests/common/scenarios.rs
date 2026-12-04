//! One function per behaviour, run on every database. They follow the PHP package's tests
//! (`HasManyDeepTest`, `HasOneDeepTest`, `CompositeKeyTest`, `IntermediateTableTest`,
//! `ConcatenationTest`, `ReversingTest`), test by test, plus this crate's own.

use laravel::db::{self, col};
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
