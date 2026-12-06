//! CLI: extract Autonomi content chunk addresses from a datamap, optionally
//! folding them into N-dimensional coordinates with `ant-fold`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};
use eyre::{bail, eyre, Context, Result};
use serde_json::json;
use xor_name::XorName;

use ant_datamap::{
    address_hex, parse_datamap, parse_peers, resolve_without_network, AddressSet, Extractor,
};

#[derive(Parser)]
#[command(
    name = "ant-datamap",
    version,
    about = "Extract every content chunk address from an Autonomi datamap",
    long_about = "Extract every content chunk address from an Autonomi self-encryption datamap.\n\n\
Large files store their datamap recursively: the top level holds the addresses of the\n\
datamap's own chunks, not the file's. This tool follows those levels down to the leaf\n\
map and reports the real content chunk addresses (only 3 would come out otherwise).\n\n\
Recursion needs network access to fetch the child datamap chunks; single-level\n\
datamaps (files up to ~12 MiB) are read entirely locally."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the content chunk addresses held by a datamap
    Extract(ExtractArgs),
    /// Extract addresses and map each into N-dimensional coordinates
    Fold(FoldArgs),
}

#[derive(Args)]
#[command(group(
    clap::ArgGroup::new("source")
        .required(true)
        .multiple(false)
        .args(["datamap", "address", "chunk"])
))]
struct SourceArgs {
    /// Local `.datamap` file (as written by `ant file upload`)
    #[arg(long, value_name = "PATH")]
    datamap: Option<PathBuf>,

    /// Public data address (64 hex characters) of a datamap chunk
    #[arg(long, value_name = "HEX")]
    address: Option<String>,

    /// Hex of a datamap chunk's content
    #[arg(long, value_name = "HEX")]
    chunk: Option<String>,

    /// Never contact the network (single-level datamaps only)
    #[arg(long)]
    offline: bool,

    /// Bootstrap peers as `ip:port`, comma separated or repeated
    #[arg(long, value_name = "ADDR", value_delimiter = ',')]
    bootstrap: Vec<String>,

    /// Also print the datamap chunk addresses that had to be fetched
    #[arg(long)]
    include_datamap_chunks: bool,
}

#[derive(Args)]
struct ExtractArgs {
    #[command(flatten)]
    source: SourceArgs,

    /// Write output here instead of stdout
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,

    /// Emit structured JSON instead of one address per line
    #[arg(long)]
    json: bool,

    /// Fetch every content chunk back and confirm its content hash matches
    #[arg(long)]
    verify: bool,
}

#[derive(Args)]
struct FoldArgs {
    #[command(flatten)]
    source: SourceArgs,

    /// Number of dimensions to fold into (1..=256)
    #[arg(short = 'd', long, value_name = "N", default_value_t = 3)]
    dimensions: usize,

    /// Emit coordinates normalised to [0.0, 1.0) for plotting
    #[arg(long)]
    normalised: bool,

    /// Write output here instead of stdout
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,

    /// Emit JSON with addresses and coordinates
    #[arg(long)]
    json: bool,

    /// Fetch every content chunk back and confirm its content hash matches
    #[arg(long)]
    verify: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Extract(args) => extract(args).await,
        Command::Fold(args) => fold(args).await,
    }
}

async fn extract(args: ExtractArgs) -> Result<()> {
    let (set, extractor) = load_and_resolve(&args.source).await?;
    verify_if_requested(&args.source, args.verify, &set, extractor).await?;

    let text = render_addresses(&set, args.source.include_datamap_chunks, args.json)?;
    write_out(&text, args.output.as_deref())
}

async fn fold(args: FoldArgs) -> Result<()> {
    ant_fold::bits_per_axis(args.dimensions)
        .map_err(|e| eyre!("invalid --dimensions {}: {e}", args.dimensions))?;

    let (set, extractor) = load_and_resolve(&args.source).await?;
    verify_if_requested(&args.source, args.verify, &set, extractor).await?;

    let addresses = if args.source.include_datamap_chunks {
        set.to_vec()
    } else {
        set.content.clone()
    };
    let text = render_points(&addresses, args.dimensions, args.normalised, args.json)?;
    write_out(&text, args.output.as_deref())
}

/// Load the datamap named by `source` and resolve it to a leaf address set.
///
/// The returned extractor is `Some` only when a network client was needed (or
/// already created) — callers reuse it for verification instead of reconnecting.
async fn load_and_resolve(source: &SourceArgs) -> Result<(AddressSet, Option<Extractor>)> {
    let (root, extractor) = load_root(source).await?;

    if !root.is_child() {
        return Ok((resolve_without_network(root)?, extractor));
    }
    if source.offline {
        // Produces the explanatory error for a recursive datamap without network.
        return Ok((resolve_without_network(root)?, extractor));
    }

    let extractor = match extractor {
        Some(extractor) => extractor,
        None => connect(source).await?,
    };
    let set = extractor.resolve(root)?;
    Ok((set, Some(extractor)))
}

async fn load_root(source: &SourceArgs) -> Result<(self_encryption::DataMap, Option<Extractor>)> {
    if let Some(path) = &source.datamap {
        let bytes =
            fs::read(path).wrap_err_with(|| format!("reading datamap file {}", path.display()))?;
        let root = parse_datamap(&bytes)
            .wrap_err_with(|| format!("parsing datamap file {}", path.display()))?;
        return Ok((root, None));
    }

    if let Some(address) = &source.address {
        if source.offline {
            bail!("--address fetches the datamap from the network; drop --offline");
        }
        let extractor = connect(source).await?;
        let root = extractor.fetch_datamap(address).await?;
        return Ok((root, Some(extractor)));
    }

    if let Some(chunk) = &source.chunk {
        let bytes = hex::decode(chunk.trim()).wrap_err("decoding --chunk hex")?;
        let root = parse_datamap(&bytes).wrap_err("parsing --chunk datamap chunk")?;
        return Ok((root, None));
    }

    bail!("no datamap source given: use --datamap, --address or --chunk");
}

async fn verify_if_requested(
    source: &SourceArgs,
    verify: bool,
    set: &AddressSet,
    extractor: Option<Extractor>,
) -> Result<()> {
    if !verify {
        return Ok(());
    }
    if source.offline {
        bail!("--verify fetches every chunk back; it cannot run with --offline");
    }
    let extractor = match extractor {
        Some(extractor) => extractor,
        None => connect(source).await?,
    };
    eprintln!(
        "verifying {} content chunk addresses against their content hashes",
        set.content.len()
    );
    extractor.verify(&set.content).await?;
    eprintln!("all {} addresses verified", set.content.len());
    Ok(())
}

/// Create a network client, honouring `--bootstrap` when it was given.
async fn connect(source: &SourceArgs) -> Result<Extractor> {
    if source.bootstrap.is_empty() {
        Extractor::connect().await.wrap_err_with(|| {
            "could not reach the default Autonomi network; pass \
             --bootstrap ip:port (see ~/.config/ant/bootstrap_peers.toml)"
        })
    } else {
        Extractor::connect_with_peers(parse_peers(&source.bootstrap)?).await
    }
}

fn render_addresses(set: &AddressSet, include_datamap: bool, json: bool) -> Result<String> {
    if json {
        let value = json!({
            "file_size": set.file_size,
            "content_chunk_count": set.content.len(),
            "datamap_chunk_count": set.datamap_chunks.len(),
            "content": set.content.iter().map(address_hex).collect::<Vec<_>>(),
            "datamap_chunks": set.datamap_chunks.iter().map(address_hex).collect::<Vec<_>>(),
        });
        return Ok(format!("{}\n", serde_json::to_string_pretty(&value)?));
    }

    let mut out = String::new();
    for address in &set.content {
        out.push_str(&address_hex(address));
        out.push('\n');
    }
    if include_datamap {
        for address in &set.datamap_chunks {
            out.push_str(&address_hex(address));
            out.push('\n');
        }
    }
    Ok(out)
}

fn render_points(
    addresses: &[XorName],
    dimensions: usize,
    normalised: bool,
    json: bool,
) -> Result<String> {
    if json {
        let points = addresses
            .iter()
            .map(|address| {
                let coords = if normalised {
                    json!(ant_fold::fold_normalised(address, dimensions)
                        .map_err(|e| eyre!("folding {:x} into {dimensions}D: {e}", address))?)
                } else {
                    // u128 coordinates exceed JSON's safe integer range; keep them exact as strings.
                    json!(ant_fold::fold(address, dimensions)
                        .map_err(|e| eyre!("folding {:x} into {dimensions}D: {e}", address))?
                        .iter()
                        .map(u128::to_string)
                        .collect::<Vec<_>>())
                };
                Ok(json!({ "address": address_hex(address), "coords": coords }))
            })
            .collect::<Result<Vec<_>>>()?;

        let value = json!({
            "dimensions": dimensions,
            "normalised": normalised,
            "points": points,
        });
        return Ok(format!("{}\n", serde_json::to_string_pretty(&value)?));
    }

    let mut out = String::new();
    for address in addresses {
        let coords = if normalised {
            ant_fold::fold_normalised(address, dimensions)
                .map_err(|e| eyre!("folding {:x} into {dimensions}D: {e}", address))?
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
        } else {
            ant_fold::fold(address, dimensions)
                .map_err(|e| eyre!("folding {:x} into {dimensions}D: {e}", address))?
                .iter()
                .map(u128::to_string)
                .collect::<Vec<_>>()
        };
        out.push_str(&coords.join(","));
        out.push('\n');
    }
    Ok(out)
}

fn write_out(text: &str, path: Option<&Path>) -> Result<()> {
    match path {
        Some(path) => {
            fs::write(path, text).wrap_err_with(|| format!("writing {}", path.display()))?;
            eprintln!(
                "wrote {} to {}",
                plural(text.lines().count(), "line"),
                path.display()
            );
            Ok(())
        }
        None => {
            print!("{text}");
            std::io::stdout().flush().wrap_err("writing to stdout")
        }
    }
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("{count} {noun}")
    } else {
        format!("{count} {noun}s")
    }
}
