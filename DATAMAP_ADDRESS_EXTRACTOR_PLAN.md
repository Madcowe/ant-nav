# Plan: Datamap Address Extractor Tool

## Context
The user wants to extract all chunk addresses (dst_hash) from a datamap stored on Autonomi, so they can be folded into N-dimensions using the existing `ant-fold` library. The `ant-fold` crate maps Autonomi XorName addresses (256-bit) to N-dimensional coordinates via Morton/Z-order encoding.

**Critical**: User previously got only 3 addresses because they missed the recursive datamap structure. Large files have multi-level datamaps where the root datamap points to child datamaps, which point to more child datamaps, until leaf datamaps contain the actual content chunk addresses.

## Current State
- Workspace: `ant-nav` with `ant-fold` crate (maps XorName ↔ N-dim coordinates)
- `autonomi` crate v0.10.2 available as dependency
- `self_encryption` crate v0.36.2 provides `DataMap`, `ChunkInfo`, and `get_root_data_map` for recursive traversal

## Datamap Structure (from self_encryption crate)
```rust
pub struct DataMap {
    pub chunk_identifiers: Vec<ChunkInfo>,  // List of chunks
    pub child: Option<usize>,               // Recursive level indicator (None = leaf/root)
}

pub struct ChunkInfo {
    pub index: usize,
    pub dst_hash: XorName,    // ← Network address (what we want)
    pub src_hash: XorName,    // Pre-encryption hash
    pub src_size: usize,      // Original size
}
```

- **Leaf datamap** (`child == None`): `chunk_identifiers` contain actual content chunks → `dst_hash` = content chunk addresses
- **Parent datamap** (`child == Some(level)`): `chunk_identifiers` contain child DataMapChunks → `dst_hash` = child datamap addresses (NOT content addresses)

## Approach
Create a new crate `ant-datamap` in the workspace that:
1. **Loads a datamap** from either:
   - Local `.datamap` file (downloaded via `ant file download --datamap`)
   - Remote `DataMapChunk` (downloaded via `autonomi::Client::data_get()`)
2. **Uses `self_encryption::get_root_data_map`** to recursively resolve all levels down to the leaf datamap containing actual content chunks
3. **Extracts all `dst_hash` addresses** (XorName) from the final leaf datamap's `chunk_identifiers`
4. **Outputs addresses** as hex strings, one per line, for piping to `ant-fold` or other tools
5. **Optional**: Directly folds addresses to N-dim coordinates using `ant-fold`

## Critical Files & Anchors
1. **New crate**: `ant-datamap/Cargo.toml` — workspace member
2. **New crate**: `ant-datamap/src/lib.rs` — core extraction logic
3. **New crate**: `ant-datamap/src/main.rs` — CLI entry point
4. **Workspace**: `Cargo.toml` — add `ant-datamap` to members
5. **Existing**: `ant-fold/src/lib.rs` — reuse `fold` function for coordinate mapping

## Step-by-Step Implementation

### 1. Add `ant-datamap` crate to workspace
- Edit `Cargo.toml`: add `"ant-datamap"` to `members`
- Create `ant-datamap/Cargo.toml` with deps: `autonomi`, `self_encryption`, `ant-fold`, `xor_name`, `tokio`, `clap`, `eyre`, `hex`, `bytes`

### 2. Implement core extraction logic (`ant-datamap/src/lib.rs`)
- `DataMapExtractor` struct wrapping `autonomi::Client`
- `ChunkFetcher` trait/closure: `FnMut(XorName) -> Result<Bytes>` — downloads a chunk by address
- `extract_from_file(path: &Path) -> Result<Vec<XorName>>`:
  1. Read file bytes
  2. Deserialize via `autonomi::Client::deserialize_data_map()` (handles both bincode and msgpack formats)
  3. Call `self_encryption::get_root_data_map(root_datamap, &mut fetcher)` where fetcher uses `client.chunk_get()` for remote, or reads from local cache for local files
  4. Extract `dst_hash` from all `chunk_identifiers` in the returned leaf DataMap
- `extract_from_chunk(data_map_chunk: &DataMapChunk) -> Result<Vec<XorName>>` — same but starts from DataMapChunk
- For local files without network: embed all chunks in the `.datamap` file? Actually `.datamap` only contains the root DataMapChunk. For full local extraction, need the chunk data too. **Simplify**: require network access for recursive resolution, or accept that local-only only works for small files (≤3 chunks, no recursion).

### 3. Implement CLI (`ant-datamap/src/main.rs`)
- `clap` commands:
  - `extract --datamap <file.datamap> [--output addresses.txt] [--network]` — extract addresses (needs network for recursive files)
  - `extract --chunk <hex_address> [--output addresses.txt]` — fetch DataMapChunk from network, extract
  - `fold --datamap <file.datamap> --dimensions N [--network]` — extract + fold to coordinates (uses `ant-fold::fold`)
- Output formats: hex (default), JSON, or coordinates

### 4. Integration with ant-fold
- Re-export or wrap `ant-fold::fold` for convenience
- CLI `fold` subcommand produces coordinate output directly

## Verification
1. **Unit test**: Create a test file, upload via `ant file upload`, download `.datamap`, run extractor with `--network`, verify addresses match uploaded chunks (count should match file size / chunk size)
2. **Integration test**: Use demonstration address `711c7e20006ff3e0ac6c1f3063286a0c1a3e4c409642e8c526173fa60bb7078a` (lucky.jpg) — download public datamap, extract addresses, fold to 3D coordinates
3. **CLI test**: `cargo run -p ant-datamap -- extract --datamap test.datamap --network` outputs hex addresses (count > 3 for large files)

## Assumptions & Contingencies
- **Datamap format**: `autonomi::Client::deserialize_data_map()` handles both bincode (old) and msgpack (new) formats. Use it.
- **Recursive datamaps**: Large files (>~3KB) have multi-level datamaps. **Must use `self_encryption::get_root_data_map`** with a chunk fetcher that downloads child DataMapChunks from the network. This is the key to getting ALL addresses.
- **Network access required** for recursive resolution: the `.datamap` file only contains the root DataMapChunk; child datamaps must be fetched from the network. For purely local extraction, only works for small files (single-level datamap).
- **If `autonomi` crate API differs**: Use `self_encryption` directly for local deserialization; only need `autonomi::Client` for network fetching.
