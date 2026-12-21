//! Writing one of this program's own files.

use std::io;
use std::path::{Path, PathBuf};

/// How many links are followed on the way to a file: more than any real
/// chain has, and an end for a link that points back at itself.
const HOPS: usize = 8;

/// Makes `text` the whole of the file at `path`, through a temporary file
/// beside it, so a failed write leaves the old file whole. Where `path` is a
/// link, as a file kept in a dotfiles folder is, the file it points to is the
/// one written and the link stays.
pub fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    let file = through_links(path);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut temp = file.clone().into_os_string();
    temp.push(".tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, &file)
}

/// The file `path` leads to: itself, or the one the link there points to.
fn through_links(path: &Path) -> PathBuf {
    let mut file = path.to_path_buf();
    for _ in 0..HOPS {
        let Ok(to) = std::fs::read_link(&file) else {
            break;
        };
        // A link names its target from the folder the link is in.
        file = match file.parent() {
            Some(dir) => dir.join(to),
            None => to,
        };
    }
    file
}
