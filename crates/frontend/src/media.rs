//! What can be told about a stored file from its path or url.

/// The folder (under the user and the day) that uploaded inputs, such as first
/// frames, are stored in. Everything else on that day was generated, whichever
/// folder the worker put it in (it is `outputs` by default).
pub const INPUT_FOLDER: &str = "input";

/// Whether the file at `path` (or url) was generated, rather than uploaded as an
/// input.
pub fn is_output(path: &str) -> bool {
    // everything but the last segment is a folder
    let mut folders = path.rsplit('/').skip(1);
    !folders.any(|folder| folder == INPUT_FOLDER)
}

const VIDEO_EXTENSIONS: [&str; 5] = ["mp4", "webm", "mov", "m4v", "mkv"];

/// The last segment of `path`.
pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

pub fn is_video(path: &str) -> bool {
    file_name(path)
        .rsplit_once('.')
        .is_some_and(|(_, ext)| VIDEO_EXTENSIONS.iter().any(|v| ext.eq_ignore_ascii_case(v)))
}
