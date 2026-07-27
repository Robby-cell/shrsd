use clap::Parser;

#[derive(Parser, Debug, Clone)]
#[command(
    author,
    version,
    about = "Securely overwrite files to prevent data recovery"
)]
pub(crate) struct Cli {
    /// Files to shred
    #[arg(required = true)]
    pub(crate) files: Vec<String>,

    /// Overwrite N times instead of the default (3)
    #[arg(short = 'n', long, default_value_t = 3)]
    pub(crate) iterations: u32,

    /// Add a final overwrite with zeros to hide shredding
    #[arg(short = 'z', long)]
    pub(crate) zero: bool,

    /// Truncate and remove file after overwriting
    #[arg(short = 'u', long)]
    pub(crate) remove: bool,

    /// Shred directories recursively
    #[arg(short = 'r', long)]
    pub(crate) recursive: bool,

    /// Change permissions to allow writing if necessary
    #[arg(short = 'f', long)]
    pub(crate) force: bool,

    /// Show progress
    #[arg(short = 'v', long)]
    pub(crate) verbose: bool,

    /// Maximum number of concurrent tasks (default: system CPU count)
    #[arg(short = 'j', long)]
    pub(crate) jobs: Option<usize>,
}
