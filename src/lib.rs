//! Relations across any number of intermediate tables for
//! [laravel-rust](https://docs.rs/laravel-rust) models, ported from
//! [`staudenmeir/eloquent-has-many-deep`](https://github.com/staudenmeir/eloquent-has-many-deep).
//!
//! A [`HasManyDeep`] relation goes from a far parent through has-many, belongs-to,
//! many-to-many (pivot) and polymorphic hops to its related models, as `hasManyDeep` does in PHP:
//!
//! ```no_run
//! use laravel::model::model;
//! use laravel_has_many_deep::{HasManyDeep, Through};
//!
//! #[model]
//! pub struct Country {
//!     pub id: i64,
//! }
//!
//! #[model]
//! pub struct User {
//!     pub id: i64,
//!     pub country_id: i64,
//! }
//!
//! #[model]
//! pub struct Post {
//!     pub id: i64,
//!     pub user_id: i64,
//! }
//!
//! #[model]
//! pub struct Comment {
//!     pub id: i64,
//!     pub post_id: i64,
//! }
//!
//! impl Country {
//!     pub fn comments() -> HasManyDeep<Country, Comment> {
//!         HasManyDeep::new(Comment::query, [Through::model::<User>(), Through::model::<Post>()])
//!     }
//! }
//!
//! # async fn example() -> laravel::Result<()> {
//! let country = Country::find_or_fail(1).await?;
//! let comments = Country::comments().get(&country).await?;
//! let page = Country::comments().query(&country)?.paginate(15).await?;
//! # Ok(()) }
//! ```
//!
//! See the README for the full list of what is and isn't ported.

mod chain;
mod deep;
mod key;
mod row;
mod spec;
mod through;

pub use chain::FromRelations;
pub use deep::{HasManyDeep, HasOneDeep};
pub use key::{CompositeKey, Key};
pub use row::{Deep, Pivot};
pub use through::{DELETED_AT, Through};

/// A model's query function, such as `Comment::query`, which `#[model]` generates.
///
/// laravel-rust has no public way to start a query of a model type from generic code, so a deep
/// relation takes the function where the PHP package takes the class name.
pub type Query<M> = fn() -> laravel::db::Builder<M>;
