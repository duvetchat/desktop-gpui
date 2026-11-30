//! The cameras (media-state.ts's listCameras and the `selectedCameraId` store): the ones the system has, the one picked
//! (`duvet_camera_id`; empty is the system's default) and why one didn't open (video.ts's cameraErrorMessage). Linux's
//! are its video4linux capture devices, read from sysfs without opening them.
const KEY: &str = "duvet_camera_id";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Camera {
    pub id: String,
    pub label: String,
}

pub fn chosen() -> String {
    crate::storage::Storage::shared().get(KEY).unwrap_or_default()
}

pub fn set_chosen(id: &str) {
    crate::storage::Storage::shared().set(KEY, id);
}

/// The cameras there are now.
pub fn cameras() -> Vec<Camera> {
    #[cfg(target_os = "linux")]
    {
        let Ok(dir) = std::fs::read_dir("/sys/class/video4linux") else { return vec![] };
        let mut found: Vec<(u32, Camera)> = dir
            .flatten()
            .filter_map(|entry| {
                let node = entry.file_name().to_string_lossy().to_string();
                let n: u32 = node.strip_prefix("video")?.parse().ok()?;
                // A camera's metadata node shares its name: only the capture one (index 0) is a camera.
                let index = std::fs::read_to_string(entry.path().join("index")).ok().and_then(|i| i.trim().parse::<u32>().ok()).unwrap_or(0);
                if index != 0 {
                    return None;
                }
                let label = std::fs::read_to_string(entry.path().join("name")).map(|l| l.trim().to_string()).unwrap_or_default();
                Some((n, Camera { id: format!("/dev/{node}"), label }))
            })
            .collect();
        found.sort_by_key(|(n, _)| *n);
        found.into_iter().map(|(_, c)| c).collect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        vec![]
    }
}

/// Why a camera didn't open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // NotAllowed and InUse come with capture (phase 6).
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

/// Opens the camera picked for a preview. None there is NotFound, as getUserMedia's NotFoundError; capturing one
/// comes with video (ROADMAP.md, phase 6), so until then any other fails.
pub fn open(id: &str) -> Result<(), OpenError> {
    let all = cameras();
    if all.is_empty() || (!id.is_empty() && !all.iter().any(|c| c.id == id)) {
        return Err(OpenError::NotFound);
    }
    Err(OpenError::Failed)
}

/// cameraName: its own name, or its place in the list.
pub fn name(camera: &Camera, index: usize) -> String {
    if camera.label.is_empty() { crate::i18n::tv("call_camera_numbered", &[("number", ((index + 1) as i64).into())]) } else { camera.label.clone() }
}
