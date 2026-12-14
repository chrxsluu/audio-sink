pub mod audio;
pub mod bluetooth;
pub mod bt_class;
pub mod outputs;
pub mod popup;
pub mod relay;
pub mod system;
pub mod update;

use crate::engine::Input;
use std::sync::Arc;

pub type Emit = Arc<dyn Fn(Input) + Send + Sync>;
