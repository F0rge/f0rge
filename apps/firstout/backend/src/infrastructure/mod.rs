//! Adapters: the database and everything else outside the process.

pub mod catalogue_webhook;
pub mod clerk;
pub mod clock;
pub mod curated_catalogue;
pub mod db;
pub mod documents;
pub mod http;
pub mod images;
mod images_tiff;
pub mod passwords;
pub mod pdf;
pub(crate) mod playground_pdfs;
pub(crate) mod playground_photos;
pub mod storage;
