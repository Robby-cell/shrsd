use std::io;
use std::path::Path;
use std::time::Duration;

use rand::RngExt;
use rand::distr::Alphanumeric;

/// Removes the read-only flag from a file on Windows
pub(crate) async fn remove_readonly(path: &Path) -> io::Result<()> {
    let metadata = tokio::fs::metadata(path).await?;
    let mut perms = metadata.permissions();

    if perms.readonly() {
        perms.set_readonly(false);
        tokio::fs::set_permissions(path, perms).await?;
    }

    Ok(())
}

/// Renames the item multiple times to wipe the name, then deletes it
pub(crate) async fn obfuscate_and_delete(path: &Path) -> io::Result<()> {
    let mut current_path = path.to_path_buf();

    let is_dir = tokio::fs::symlink_metadata(&current_path).await?.is_dir();

    let file_name_len = current_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.len())
        .unwrap_or(8);

    tokio::time::sleep(Duration::from_millis(50)).await;

    for len in (1..=file_name_len).rev() {
        let new_name: String = {
            let mut rng = rand::rngs::ThreadRng::default();
            (&mut rng)
                .sample_iter(&Alphanumeric)
                .take(len)
                .map(char::from)
                .collect()
        };

        let new_path = current_path.with_file_name(&new_name);

        for _ in 0..5 {
            if tokio::fs::rename(&current_path, &new_path).await.is_ok() {
                current_path = new_path.clone();
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    for attempt in 0..5 {
        let result = if is_dir {
            tokio::fs::remove_dir(&current_path).await
        } else {
            tokio::fs::remove_file(&current_path).await
        };

        match result {
            Ok(_) => break,
            Err(e) if attempt == 4 => return Err(e),
            Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }

    Ok(())
}
