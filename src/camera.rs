//! The cameras (media-state.ts's listCameras and the `selectedCameraId` store): the ones the system has, the one picked
//! (`duvet_camera_id`; empty is the system's default) and why one didn't open (video.ts's cameraErrorMessage). Opening
//! one is `capture::open_camera`.
const KEY: &str = "duvet_camera_id";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Camera {
    pub id: String,
    pub label: String,
}

pub fn chosen() -> String {
    crate::storage::Storage::shared().get(KEY).unwrap_or_default()
}

/// Another camera picked (Settings, the camera's menu): a camera on in voice switches to it.
pub fn set_chosen(id: &str) {
    if chosen() == id {
        return;
    }
    crate::storage::Storage::shared().set(KEY, id);
    crate::voice::camera::switch();
}

/// The cameras there are now, as the system lists them (kessel-video: V4L2, Media Foundation, AVFoundation). Doesn't
/// open any.
pub fn cameras() -> Vec<Camera> {
    crate::capture::backend().cameras().into_iter().map(|c| Camera { id: c.id, label: c.name }).collect()
}

/// Why a camera didn't open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    NotAllowed,
    InUse,
    NotFound,
    Failed,
}

/// cameraErrorMessage.
pub fn error_message(e: OpenError) -> String {
    crate::i18n::t(match e {
        OpenError::NotAllowed => "call_camera_not_allowed",
        OpenError::InUse => "call_camera_in_use",
        OpenError::NotFound => "call_camera_not_found",
        OpenError::Failed => "call_camera_failed",
    })
}

/// cameraName: its own name, or its place in the list.
pub fn name(camera: &Camera, index: usize) -> String {
    if camera.label.is_empty() { crate::i18n::tv("call_camera_numbered", &[("number", ((index + 1) as i64).into())]) } else { camera.label.clone() }
}
