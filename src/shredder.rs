use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::cli::Cli;
use crate::passes;
use crate::platform;

/// Entry point for processing a path asynchronously
pub(crate) fn process_target(
    path: PathBuf,
    config: Arc<Cli>,
    mp: Arc<MultiProgress>,
    semaphore: Arc<Semaphore>,
    cancel_token: CancellationToken,
) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>> {
    Box::pin(async move {
        if cancel_token.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Operation cancelled",
            ));
        }

        let meta = match tokio::fs::symlink_metadata(&path).await {
            Ok(m) => m,
            Err(_) => return Ok(()), // Skip if file doesn't exist or is inaccessible
        };

        if meta.is_symlink() {
            if config.verbose {
                mp.suspend(|| println!("shred: skipping symlink {}", path.display()));
            }
            return Ok(());
        }

        if meta.is_dir() {
            if config.recursive {
                let mut read_dir = tokio::fs::read_dir(&path).await?;
                let mut entries = Vec::new();

                while let Some(entry) = read_dir.next_entry().await? {
                    entries.push(entry.path());
                }

                drop(read_dir);

                let mut tasks = tokio::task::JoinSet::new();

                for child_path in entries {
                    let config = Arc::clone(&config);
                    let mp = Arc::clone(&mp);
                    let semaphore = Arc::clone(&semaphore);
                    let cancel_token = cancel_token.clone();

                    tasks.spawn(process_target(
                        child_path,
                        config,
                        mp,
                        semaphore,
                        cancel_token,
                    ));
                }

                let mut dir_success = true;

                loop {
                    tokio::select! {
                        _ = cancel_token.cancelled() => {
                            tasks.shutdown().await;
                            dir_success = false;
                            break;
                        }
                        res = tasks.join_next() => {
                            match res {
                                Some(Ok(Ok(()))) => {}
                                Some(Ok(Err(e))) => {
                                    dir_success = false;
                                    if config.verbose {
                                        mp.suspend(|| eprintln!("shred error: {}", e));
                                    }
                                }
                                Some(Err(e)) => {
                                    dir_success = false;
                                    if config.verbose {
                                        mp.suspend(|| eprintln!("shred task failed: {}", e));
                                    }
                                }
                                None => break,
                            }
                        }
                    }
                }

                if cancel_token.is_cancelled() {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "Operation cancelled",
                    ));
                }

                if dir_success && config.remove {
                    if config.force {
                        platform::remove_readonly(&path).await?;
                    }
                    if config.verbose {
                        mp.suspend(|| println!("shred: removing directory {}", path.display()));
                    }
                    platform::obfuscate_and_delete(&path).await?;
                    if config.verbose {
                        mp.suspend(|| println!("shred: removed directory {}", path.display()));
                    }
                }
            } else {
                eprintln!(
                    "shred: {}: is a directory (use -r to shred recursively)",
                    path.display()
                );
            }
            return Ok(());
        }

        process_file(&path, &config, &mp, &semaphore, &cancel_token).await
    })
}

/// The actual file overwriting logic
async fn process_file(
    path: &Path,
    config: &Cli,
    mp: &MultiProgress,
    semaphore: &Semaphore,
    cancel_token: &CancellationToken,
) -> io::Result<()> {
    // Select on cancellation while waiting for semaphore permit
    let _permit = tokio::select! {
        _ = cancel_token.cancelled() => {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Operation cancelled",
            ));
        }
        permit = semaphore.acquire() => {
            permit.map_err(|_| io::Error::new(io::ErrorKind::Interrupted, "Semaphore closed"))?
        }
    };

    if cancel_token.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Operation cancelled",
        ));
    }

    if config.force {
        platform::remove_readonly(path).await?;
    }

    let mut file = tokio::fs::OpenOptions::new().write(true).open(path).await?;
    let size = file.metadata().await?.len();

    let pb = if config.verbose {
        let pb = mp.add(ProgressBar::new(size));
        pb.set_style(
            ProgressStyle::with_template(
                "{msg}\n{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {bytes}/{total_bytes} ({eta})"
            )
            .unwrap()
            .progress_chars("#>-")
        );
        pb
    } else {
        ProgressBar::hidden()
    };

    let mut pass_err = None;

    for pass in 1..=config.iterations {
        if cancel_token.is_cancelled() {
            pass_err = Some(io::Error::new(
                io::ErrorKind::Interrupted,
                "Operation cancelled",
            ));
            break;
        }

        if config.verbose {
            pb.set_position(0);
            pb.set_message(format!(
                "shredding: {} (pass {}/{})",
                path.display(),
                pass,
                config.iterations
            ));
        }

        if let Err(e) = passes::write_random_pass(&mut file, size, &pb, cancel_token).await {
            pass_err = Some(e);
            break;
        }
    }

    if pass_err.is_none() && config.zero {
        if cancel_token.is_cancelled() {
            pass_err = Some(io::Error::new(
                io::ErrorKind::Interrupted,
                "Operation cancelled",
            ));
        } else {
            if config.verbose {
                pb.set_position(0);
                pb.set_message(format!("shredding: {} (pass zero)", path.display()));
            }

            if let Err(e) = passes::write_zero_pass(&mut file, size, &pb, cancel_token).await {
                pass_err = Some(e);
            }
        }
    }

    if let Some(err) = pass_err {
        if config.verbose {
            pb.finish_with_message(format!("{} interrupted.", path.display()));
        }
        mp.remove(&pb);
        return Err(err);
    }

    if config.verbose {
        pb.finish_with_message(format!("{} overwritten successfully.", path.display()));
    }
    mp.remove(&pb);

    drop(file);

    if config.remove {
        if config.verbose {
            mp.suspend(|| println!("shred: removing {}", path.display()));
        }
        platform::obfuscate_and_delete(path).await?;
    }

    Ok(())
}
