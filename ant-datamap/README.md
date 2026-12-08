# ant-datamap

Extract **every** content chunk address from an Autonomi self-encryption
datamap, and optionally fold those addresses into N-dimensional coordinates with
[`ant-fold`](../ant-fold).

## Why the top level is not the answer

A datamap is not a flat list of the file's chunk addresses. When a file encrypts
to more than 3 chunks, the datamap is itself encrypted into chunks and the
surviving map holds *those* addresses instead
(`self_encryption::shrink_data_map`):

| Map | `child` | Meaning of `chunk_identifiers[].dst_hash` |
| --- | --- | --- |
| leaf | `None` | content chunk addresses |
| child | `Some(level)` | datamap chunk addresses — one level must be fetched and decrypted |

Reading only the root therefore gives 3 addresses for anything over ~12 MiB.
`ant-datamap` walks down with `self_encryption::get_root_data_map` until the leaf
map, then reports the content addresses (and, separately, the datamap chunks it
had to fetch).

`--verify` fetches each address back and checks its BLAKE3 content hash, which
proves the address set is right end to end.

## Usage

```sh
# Private datamap downloaded or produced by `ant file upload`
ant-datamap extract --datamap holiday.jpg.datamap

# Public data address of a datamap chunk (lucky.jpg demo)
ant-datamap extract --address 711c7e20006ff3e0ac6c1f3063286a0c1a3e4c409642e8c526173fa60bb7078a

# Verify the addresses against the network, and fold them into 3D
ant-datamap fold --address 711c7e20... --dimensions 3 --verify -o coords.csv

# Plot-friendly normalised coordinates
ant-datamap fold --datamap big.tar.datamap --dimensions 3 --normalised

# With explicit bootstrap peers (see `~/.config/ant/bootstrap_peers.toml`)
ant-datamap extract --address 711c7e20... \
  --bootstrap 207.148.94.42:10000,45.77.50.10:10000
```

Sources are mutually exclusive:

| Flag | Input | Network |
| --- | --- | --- |
| `--datamap <path>` | `.datamap` file (msgpack, legacy JSON, bincode or hex) | needed if the map has child levels |
| `--address <hex>` | public data address of a datamap chunk | always |
| `--chunk <hex>` | hex of a datamap chunk's content | needed if recursive |
| `--offline` | forbid all network access | never |
| `--bootstrap <ip:port,…>` | explicit peers instead of the bundled contacts list | the fallback when bundled contacts are unreachable |

Output formats:

- `extract` text: one hex address per line (`--include-datamap-chunks` appends
  the datamap chunk addresses that had to be fetched, one per recursion level).
- `extract --json`: `file_size`, `content_chunk_count`, `datamap_chunk_count`,
  and both address lists (`content`, `datamap_chunks`).
- `fold` text: `x,y,z` per line, ready for `gnuplot`/`plotly`.
- `fold --json`: `{address, coords}` per point; exact `u128` coordinates are
  strings because they exceed JSON's safe integer range, `--normalised` values
  are numbers.
- Progress and verification messages go to stderr, so stdout stays pipeable.

## Library

```rust
use ant_datamap::{Extractor, parse_datamap};

# async fn example() -> eyre::Result<()> {
let extractor = Extractor::connect().await?;
let root = extractor.fetch_datamap("711c7e20...").await?;
let set = extractor.resolve(root)?;
for address in &set.content {
    println!("{:x}", address);
}
# Ok(()) }
```

Offline resolution of a leaf map, or resolution against your own chunk store:

```rust
use ant_datamap::{parse_datamap, resolve, resolve_without_network};

# fn example(bytes: &[u8]) -> eyre::Result<()> {
let root = parse_datamap(bytes)?;
let set = resolve_without_network(root)?;            // leaf maps only
let set = resolve(root, |name| store_chunk(name))?;  // any depth
# Ok(()) }
```

## Limits

- Recursive resolution needs a multi-threaded Tokio runtime (the chunk fetcher
  bridges the async client into `get_root_data_map` with `block_in_place`); the
  binary uses `#[tokio::main]`, and the library returns an error rather than
  panicking on a current-thread runtime.
- Datamaps from the pre-0.34 `DataMapLevel` scheme are not supported; every
  datamap produced by current `ant` releases is.
- Network access goes through [`ant-core`](https://crates.io/crates/ant-core), the
  client stack the installed `ant` ships (Saorsa/QUIC transport). `autonomi`
  0.10.2 was tried first and could not bootstrap against mainnet: it dials
  libp2p/TCP peers that carry peer ids, and this network answers on QUIC.

## License

MIT — see [LICENSE](../LICENSE).
