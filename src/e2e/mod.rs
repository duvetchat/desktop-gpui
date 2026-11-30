//! End-to-end encryption (lib/e2e): the core's host (`core`), the routes (`api`), the engine's record (`store`), the
//! CBOR of signed objects (`cbor`), and the engine that carries what the core makes to the API and back.
pub mod api;
pub mod app;
pub mod cbor;
pub mod content;
pub mod core;
pub mod engine;
pub mod files;
pub mod decrypted;
pub mod store;

pub use engine::uuidv7;
