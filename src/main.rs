mod cli;
mod passes;
mod platform;
mod shredder;

use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use indicatif::MultiProgress;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use cli::Cli;

#[tokio::main]
async fn main() {
    let cli = Arc::new(Cli::parse());
    let cancel_token = CancellationToken::new();

    // Spawn a dedicated OS thread for signal handling.
    // This ensures signal detection is NEVER delayed by worker thread I/O.
    let shutdown_token = cancel_token.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Failed to create signal runtime");

        rt.block_on(async move {
            // First signal: Trigger cancellation token
            listen_for_signal().await;
            eprintln!("\nshred: Interrupt signal received. Cancelling operations... (Press Ctrl+C again to force exit)");
            shutdown_token.cancel();

            // Second signal: Immediate force exit bypassing Tokio runtime cleanup
            listen_for_signal().await;
            eprintln!("\nshred: Force exiting!");
            std::process::exit(130);
        });
    });

    // Concurrency setup
    let default_jobs = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let jobs = cli.jobs.unwrap_or(default_jobs).max(1);
    let semaphore = Arc::new(Semaphore::new(jobs));

    let mp = Arc::new(MultiProgress::new());
    let mut tasks = tokio::task::JoinSet::new();

    for file_path in &cli.files {
        let path = PathBuf::from(file_path);
        let cli = Arc::clone(&cli);
        let mp = Arc::clone(&mp);
        let semaphore = Arc::clone(&semaphore);
        let cancel_token = cancel_token.clone();

        tasks.spawn(async move {
            let display_name = path.display().to_string();
            let res = shredder::process_target(path, cli, mp, semaphore, cancel_token).await;
            (display_name, res)
        });
    }

    let mut success = true;

    loop {
        tokio::select! {
            _ = cancel_token.cancelled() => {
                // Abort active tasks in JoinSet
                tasks.shutdown().await;
                eprintln!("shred: Operations aborted.");
                // Immediately exit process to prevent Tokio's Runtime::drop from hanging
                // on background spawn_blocking disk I/O threads.
                std::process::exit(130);
            }
            res = tasks.join_next() => {
                match res {
                    Some(Ok((path_str, Err(e)))) => {
                        if e.kind() != std::io::ErrorKind::Interrupted {
                            eprintln!("shred: {}: failed to shred - {}", path_str, e);
                        }
                        success = false;
                    }
                    Some(Err(e)) => {
                        if !e.is_cancelled() {
                            eprintln!("shred: task join error - {}", e);
                        }
                        success = false;
                    }
                    Some(Ok((_, Ok(())))) => {}
                    None => {
                        // All tasks completed normally
                        break;
                    }
                }
            }
        }
    }

    if !success {
        std::process::exit(1);
    }
}

async fn listen_for_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
