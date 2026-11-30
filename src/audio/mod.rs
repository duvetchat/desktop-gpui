//! What the app does with audio beyond its own sounds: voice notes decoded (`decode`), their bars, and playing them at
//! another speed without changing their pitch (`stretch`), as a browser's audio element does.
pub mod decode;
pub mod input;
pub mod loopback;
pub mod record;
pub mod stretch;
