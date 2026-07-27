use std::io::{self, SeekFrom};

use indicatif::ProgressBar;
use rand::Rng;
use tokio::fs::File;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

const BUFFER_SIZE: usize = 64 * 1024; // 64 KB chunk size

/// Overwrites the file with cryptographically random data
pub(crate) async fn write_random_pass(
    file: &mut File,
    size: u64,
    pb: &ProgressBar,
    cancel_token: &CancellationToken,
) -> io::Result<()> {
    tokio::select! {
        _ = cancel_token.cancelled() => {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "shredding operation cancelled"));
        }
        res = file.seek(SeekFrom::Start(0)) => {
            res?;
        }
    }

    let mut buffer = vec![0u8; BUFFER_SIZE];
    let mut bytes_written: u64 = 0;

    while bytes_written < size {
        if cancel_token.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "shredding operation cancelled",
            ));
        }

        let to_write = std::cmp::min(BUFFER_SIZE as u64, size - bytes_written) as usize;

        {
            let mut rng = rand::rngs::ThreadRng::default();
            rng.fill_bytes(&mut buffer[..to_write]);
        }

        tokio::select! {
            _ = cancel_token.cancelled() => {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "shredding operation cancelled",
                ));
            }
            res = file.write_all(&buffer[..to_write]) => {
                res?;
            }
        }

        bytes_written += to_write as u64;
        pb.inc(to_write as u64);
    }

    tokio::select! {
        _ = cancel_token.cancelled() => {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "shredding operation cancelled",
            ));
        }
        res = file.sync_data() => {
            res?;
        }
    }

    Ok(())
}

/// Overwrites the file with purely zeros
pub(crate) async fn write_zero_pass(
    file: &mut File,
    size: u64,
    pb: &ProgressBar,
    cancel_token: &CancellationToken,
) -> io::Result<()> {
    tokio::select! {
        _ = cancel_token.cancelled() => {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "shredding operation cancelled"));
        }
        res = file.seek(SeekFrom::Start(0)) => {
            res?;
        }
    }

    let buffer = vec![0u8; BUFFER_SIZE];
    let mut bytes_written: u64 = 0;

    while bytes_written < size {
        if cancel_token.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "shredding operation cancelled",
            ));
        }

        let to_write = std::cmp::min(BUFFER_SIZE as u64, size - bytes_written) as usize;

        tokio::select! {
            _ = cancel_token.cancelled() => {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "shredding operation cancelled",
                ));
            }
            res = file.write_all(&buffer[..to_write]) => {
                res?;
            }
        }

        bytes_written += to_write as u64;
        pb.inc(to_write as u64);
    }

    tokio::select! {
        _ = cancel_token.cancelled() => {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "shredding operation cancelled",
            ));
        }
        res = file.sync_data() => {
            res?;
        }
    }

    Ok(())
}
