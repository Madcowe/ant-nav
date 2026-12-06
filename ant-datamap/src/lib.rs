//! # ant-datamap
//!
//! Extract **every** content chunk address from an Autonomi self-encryption
//! datamap.
//!
//! ## Why this is not a one-liner
//!
//! A datamap is not a flat list of the file's chunk addresses. Large files have
//! their datamap *shrunk*: the map itself is encrypted into chunks, and the map
//! that survives holds the addresses of those datamap chunks instead of the
//! file's content chunks ([`self_encryption::shrink_data_map`]).
//!
//! * leaf map (`child == None`) — `chunk_identifiers[].dst_hash` are **content**
//!   chunk addresses.
//! * child map (`child == Some(level)`) — `chunk_identifiers[].dst_hash` are
//!   **datamap** chunk addresses; each level must be fetched and decrypted to
//!   reach the next one.
//!
//! Reading only the top level therefore yields 3 addresses for any file over
//! ~12 MiB — the 3 datamap chunks. [`resolve`] descends with
//! [`self_encryption::get_root_data_map`] until it reaches the leaf, and returns
//! both sets of addresses separately.
//!
//! ## Quick start
//!
//! ```no_run
//! # async fn example() -> eyre::Result<()> {
//! use ant_datamap::Extractor;
//!
//! let extractor = Extractor::connect().await?;
//! let datamap = extractor
//!     .fetch_datamap("711c7e20006ff3e0ac6c1f3063286a0c1a3e4c409642e8c526173fa60bb7078a")
//!     .await?;
//! let set = extractor.resolve(datamap)?;
//! for address in &set.content {
//!     println!("{:x}", address);
//! }
//! # Ok(()) }
//! ```
//!
//! ## Input formats
//!
//! [`parse_datamap`] sniffs the format, so files written by `ant`, `ant-gui`
//! and hand-piped hex all load:
//!
//! | Input | Producer |
//! | --- | --- |
//! | msgpack `DataMap` | `ant file upload` → `<name>.datamap` (canonical) |
//! | JSON `DataMap` | legacy `ant-gui` datamaps |
//! | bincode `DataMap` | raw `DataMap::to_bytes()` dumps |
//! | hex text | a datamap chunk printed/exported as hex |

use std::collections::HashSet;

use ant_core::data::{Client, ClientConfig};
use bytes::Bytes;
use eyre::{bail, eyre, Context, Result};
use self_encryption::{get_root_data_map, hash::content_hash, DataMap};
use xor_name::XorName;

/// Hex characters in a full [`XorName`].
pub const ADDRESS_HEX_LEN: usize = 64;

/// Turn `ip:port` strings into bootstrap peer socket addresses.
pub fn parse_peers<I, S>(peers: I) -> Result<Vec<std::net::SocketAddr>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out: Vec<std::net::SocketAddr> = Vec::new();

    for raw in peers {
        let raw = raw.as_ref().trim();
        if raw.is_empty() {
            continue;
        }
        let socket: std::net::SocketAddr = raw
            .parse()
            .map_err(|e| eyre!("invalid bootstrap peer {raw:?} (expected ip:port): {e}"))?;
        if !out.contains(&socket) {
            out.push(socket);
        }
    }

    if out.is_empty() {
        bail!("no bootstrap peers given");
    }
    Ok(out)
}

/// Result type handed to [`self_encryption::get_root_data_map`]'s fetcher.
type FetchResult = std::result::Result<Bytes, self_encryption::Error>;

/// Addresses discovered while resolving a datamap down to its leaf level.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddressSet {
    /// Content chunk addresses — the leaf datamap's `dst_hash`es, in map order.
    pub content: Vec<XorName>,
    /// Datamap chunk addresses fetched on the way down, in fetch order.
    ///
    /// Empty when the input datamap was already a leaf.
    pub datamap_chunks: Vec<XorName>,
    /// Plaintext size the addressed content reconstructs, from the leaf map.
    pub file_size: usize,
}

impl AddressSet {
    /// Content addresses, then datamap chunk addresses.
    pub fn iter_all(&self) -> impl Iterator<Item = &XorName> {
        self.content.iter().chain(self.datamap_chunks.iter())
    }

    /// Total number of distinct addresses held.
    pub fn len(&self) -> usize {
        self.content.len() + self.datamap_chunks.len()
    }

    /// Whether no addresses were found (never true for a real datamap).
    pub fn is_empty(&self) -> bool {
        self.content.is_empty() && self.datamap_chunks.is_empty()
    }

    /// Every address, content first then datamap chunks.
    pub fn to_vec(&self) -> Vec<XorName> {
        self.iter_all().copied().collect()
    }
}

/// Format a [`XorName`] as 64 lowercase hex characters.
pub fn address_hex(name: &XorName) -> String {
    format!("{name:x}")
}

/// Parse a 64-character hex [`XorName`].
pub fn parse_address(text: &str) -> Result<XorName> {
    let text = text.trim();
    if text.len() != ADDRESS_HEX_LEN {
        bail!(
            "expected {ADDRESS_HEX_LEN} hex characters for an address, got {} in {text:?}",
            text.len()
        );
    }
    let mut bytes = [0u8; 32];
    hex::decode_to_slice(text, &mut bytes)
        .map_err(|e| eyre!("invalid hex address {text:?}: {e}"))?;
    Ok(XorName(bytes))
}

/// Parse a datamap from raw bytes, sniffing the supported formats.
///
/// Tries, in order: msgpack (the canonical `.datamap` written by `ant`), JSON
/// (legacy `ant-gui`), hex text wrapping any of those, then bincode.
pub fn parse_datamap(bytes: &[u8]) -> Result<DataMap> {
    if bytes.is_empty() {
        bail!("datamap input is empty");
    }

    if let Some(decoded) = hex_text(bytes)? {
        return parse_binary_datamap(&decoded, "hex-decoded datamap bytes");
    }
    parse_binary_datamap(bytes, "datamap bytes")
}

/// Decode `bytes` as hex text, if that is what it is.
fn hex_text(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Ok(None);
    };
    let text = text.trim();
    if text.len() < 2 || !text.len().is_multiple_of(2) {
        return Ok(None);
    }
    if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    Ok(Some(
        hex::decode(text).wrap_err("decoding hex datamap input")?,
    ))
}

/// Maximum datamap size we'll attempt to deserialize (4 MiB).
///
/// A datamap that exceeds this would itself be chunked by self-encryption,
/// so anything larger is either malformed or malicious. This prevents
/// unbounded allocation from crafted inputs (e.g., a tiny bincode payload
/// claiming billions of chunks).
const MAX_DATAMAP_BYTES: usize = 4 * 1024 * 1024;

fn parse_binary_datamap(bytes: &[u8], what: &str) -> Result<DataMap> {
    if bytes.len() > MAX_DATAMAP_BYTES {
        bail!(
            "{what} is {} bytes ({} MiB), exceeding the {MAX_DATAMAP_BYTES}-byte \
             ({}) datamap size limit",
            bytes.len(),
            bytes.len() / (1024 * 1024),
            MAX_DATAMAP_BYTES / (1024 * 1024)
        );
    }

    let mut errors: Vec<String> = Vec::new();

    match rmp_serde::from_slice::<DataMap>(bytes) {
        Ok(map) => return validated(map, what, "msgpack"),
        Err(e) => errors.push(format!("msgpack: {e}")),
    }
    match serde_json::from_slice::<DataMap>(bytes) {
        Ok(map) => return validated(map, what, "JSON"),
        Err(e) => errors.push(format!("JSON: {e}")),
    }
    match DataMap::from_bytes(bytes) {
        Ok(map) => return validated(map, what, "bincode"),
        Err(e) => errors.push(format!("bincode: {e}")),
    }

    bail!(
        "could not deserialize {what} as a self-encryption DataMap ({}): {}",
        errors.join("; "),
        describe(bytes)
    )
}

fn validated(map: DataMap, what: &str, format: &str) -> Result<DataMap> {
    validate_datamap(&map)
        .wrap_err_with(|| format!("{what} parsed as {format} but is not a usable datamap"))?;
    Ok(map)
}

/// Reject maps whose chunk indices are not exactly `0..n`.
///
/// This is what stops a format guess (bincode has no magic number) from being
/// accepted as a valid datamap.
pub fn validate_datamap(map: &DataMap) -> Result<()> {
    if map.chunk_identifiers.is_empty() {
        bail!("datamap has no chunks");
    }
    let mut indices: Vec<usize> = map
        .chunk_identifiers
        .iter()
        .map(|info| info.index)
        .collect();
    indices.sort_unstable();
    if indices
        .iter()
        .enumerate()
        .any(|(position, index)| position != *index)
    {
        bail!(
            "datamap chunk indices are not contiguous from 0 (found {} chunks, child = {:?})",
            indices.len(),
            map.child
        );
    }
    Ok(())
}

fn describe(bytes: &[u8]) -> String {
    let head = &bytes[..bytes.len().min(16)];
    format!("first bytes: {}", hex::encode(head))
}

/// Resolve `root` to its leaf datamap and collect the addresses it holds.
///
/// `fetch` is called for every datamap chunk that has to be downloaded; it is
/// never called when `root` is already a leaf map.
///
/// # Errors
/// Fails if a chunk cannot be fetched or a level cannot be decrypted, and if
/// the resolved map still claims to have a child level.
pub fn resolve<F>(root: DataMap, mut fetch: F) -> Result<AddressSet>
where
    F: FnMut(XorName) -> FetchResult,
{
    let mut order: Vec<XorName> = Vec::new();
    let mut seen: HashSet<XorName> = HashSet::new();

    let leaf = {
        let mut tracking = |name: XorName| -> FetchResult {
            let chunk = fetch(name)?;
            if seen.insert(name) {
                order.push(name);
            }
            Ok(chunk)
        };
        get_root_data_map(root, &mut tracking)
            .map_err(|e| eyre!("resolving the datamap to its leaf level failed: {e}"))?
    };

    if leaf.is_child() {
        bail!(
            "internal error: resolved datamap still carries child level {:?}",
            leaf.child
        );
    }

    let content: Vec<XorName> = leaf
        .chunk_identifiers
        .iter()
        .map(|info| info.dst_hash)
        .collect();
    let file_size = leaf.original_file_size();

    Ok(AddressSet {
        content,
        datamap_chunks: order,
        file_size,
    })
}

/// Resolve a datamap without touching the network.
///
/// # Errors
/// Fails for anything but a leaf datamap: the child levels exist only as
/// encrypted chunks on the network.
pub fn resolve_without_network(root: DataMap) -> Result<AddressSet> {
    if root.is_child() {
        bail!(
            "datamap has child level {:?} ({} datamap chunks): its content chunk addresses \
             are only recoverable by fetching and decrypting those chunks — rerun without \
             --offline, or with network access",
            root.child,
            root.chunk_identifiers.len()
        );
    }
    resolve(root, |name| {
        Err(self_encryption::Error::Generic(format!(
            "offline: refusing to fetch chunk {name:x}"
        )))
    })
}

/// Network-backed datamap resolution.
///
/// Thin wrapper over [`ant_core::data::Client`] that keeps the chunk-fetch
/// bridging in one place.
pub struct Extractor {
    client: Client,
}

impl Extractor {
    /// Connect using the bootstrap peers bundled with the `ant-core` release.
    pub async fn connect() -> Result<Self> {
        let seeds = ant_core::network_defaults::bundled_bootstrap_seeds()
            .map_err(|e| eyre!("reading the bundled bootstrap peers: {e}"))?;
        if seeds.quic.is_empty() {
            bail!("the bundled bootstrap list is empty; pass --bootstrap ip:port instead");
        }
        let client = Client::connect_multiaddrs(&seeds.quic, ClientConfig::default())
            .await
            .wrap_err("connecting to the Autonomi network")?;
        Ok(Self { client })
    }

    /// Connect through explicit peers, as `ant --bootstrap` does.
    ///
    /// Loopback peers switch the client into local-network mode, which the
    /// transport requires to dial them at all.
    pub async fn connect_with_peers(peers: Vec<std::net::SocketAddr>) -> Result<Self> {
        if peers.is_empty() {
            bail!("no bootstrap peers given");
        }
        let config = ClientConfig {
            allow_loopback: peers.iter().any(|peer| peer.ip().is_loopback()),
            ..Default::default()
        };
        let client = Client::connect(&peers, config)
            .await
            .wrap_err("connecting to the Autonomi network via the given bootstrap peers")?;
        Ok(Self { client })
    }

    /// Wrap an existing client.
    pub fn with_client(client: Client) -> Self {
        Self { client }
    }

    /// Fetch one chunk, failing when the network has nothing at `address`.
    async fn chunk(&self, address: &XorName) -> Result<Bytes> {
        match self.client.chunk_get(&address.0).await {
            Ok(Some(chunk)) => Ok(chunk.content),
            Ok(None) => bail!("no chunk stored at {address:x}"),
            Err(e) => Err(eyre!("fetching chunk {address:x}: {e}")),
        }
    }

    /// Fetch the datamap chunk stored at a public data address.
    pub async fn fetch_datamap(&self, address: &str) -> Result<DataMap> {
        let address = parse_address(address)?;
        let bytes = self
            .chunk(&address)
            .await
            .wrap_err_with(|| format!("datamap chunk {address:x}"))?;
        parse_datamap(&bytes).wrap_err_with(|| format!("datamap chunk {address:x}"))
    }

    /// Resolve a datamap to its leaf level, fetching child datamap chunks.
    ///
    /// The chunk fetcher bridges the async client into
    /// [`self_encryption::get_root_data_map`] with [`tokio::task::block_in_place`],
    /// so this needs a multi-threaded runtime; on a current-thread runtime it
    /// returns an error instead of panicking.
    pub fn resolve(&self, root: DataMap) -> Result<AddressSet> {
        if root.is_child() && !on_multi_thread_runtime() {
            bail!(
                "resolving a child datamap needs a multi-threaded Tokio runtime; \
                 this one is current-thread"
            );
        }

        let client = &self.client;
        resolve(root, move |name| {
            let fetched = tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current()
                    .block_on(async { client.chunk_get(&name.0).await })
            });
            match fetched {
                Ok(Some(chunk)) => Ok(chunk.content),
                Ok(None) => Err(self_encryption::Error::Generic(format!(
                    "no chunk stored at {name:x}"
                ))),
                Err(e) => Err(self_encryption::Error::Generic(format!(
                    "fetching chunk {name:x} failed: {e}"
                ))),
            }
        })
    }

    /// Fetch every address back and check that its content hashes to itself.
    ///
    /// Autonomi chunks are content-addressed, so a mismatch means the address
    /// is wrong — this is the end-to-end proof that a resolution was correct.
    pub async fn verify(&self, addresses: &[XorName]) -> Result<()> {
        for (position, address) in addresses.iter().enumerate() {
            let content = self
                .chunk(address)
                .await
                .wrap_err_with(|| format!("verifying chunk {position}"))?;
            let actual = content_hash(&content);
            if actual != *address {
                bail!(
                    "chunk {position} at {address:x} has content hash {actual:x} — address is wrong"
                );
            }
        }
        Ok(())
    }
}

fn on_multi_thread_runtime() -> bool {
    matches!(
        tokio::runtime::Handle::try_current().map(|handle| handle.runtime_flavor()),
        Ok(tokio::runtime::RuntimeFlavor::MultiThread)
    )
}
