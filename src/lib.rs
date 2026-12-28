#![allow(
    clippy::elidable_lifetime_names,
    clippy::too_many_lines,
    clippy::unused_self,
    clippy::struct_field_names,
    clippy::needless_pass_by_value
)]
pub mod batch;
pub mod cli;
pub mod core;

pub(crate) use salsa::Database as Db;
