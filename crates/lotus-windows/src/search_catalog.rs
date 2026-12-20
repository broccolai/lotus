mod cache;
mod resolver;
mod shortcuts;
mod sources;
pub use cache::{RefreshStatus, SearchCatalogCache};
pub use resolver::{ApplicationResolutionExplanation, ApplicationResolver};
pub(crate) use sources::known_folder;
