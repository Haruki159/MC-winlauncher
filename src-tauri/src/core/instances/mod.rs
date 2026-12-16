mod manager;
mod model;

pub use manager::{InstanceManager, GAME_DIR, GAME_SUBDIRS, INSTANCE_FILE, LAUNCH_PROFILE_FILE};
pub use model::{CreateInstanceInput, Instance, LoaderKind, UpdateInstanceInput};
