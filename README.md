# ant-nav

Tools for navigating [Autonomi](https://autonomi.com) content addresses in
N-dimensional space.

## Crates

| Crate | What it does |
|---|---|
| [`ant-fold`](ant-fold) | Deterministic mapping between 256-bit `XorName` addresses and N-dimensional coordinates via Z-order (Morton) bit-interleaving. Lossless round-trip for any dimension count 2–256. |
| [`ant-datamap`](ant-datamap) | Library + CLI that extracts every content chunk address from an Autonomi self-encryption datamap, recursively resolving multi-level datamaps. Optionally folds the addresses into coordinates using `ant-fold`. |

## Why

Autonomi stores files as encrypted chunks addressed by BLAKE3 hash (`XorName`).
For files over ~12 MiB the datamap itself is split into chunks, so reading only
the root datamap yields 3 addresses (the datamap chunks), not the content
chunks. `ant-datamap` walks the full recursion to get every content address.

Once you have the addresses, `ant-fold` maps them into coordinates for
visualisation, spatial indexing, or any application that benefits from
treating the 256-bit address space as a geometric space.

## Quick start

```sh
# Extract every content chunk address from a datamap
ant-datamap extract --datamap myfile.datamap

# Fold them into 3D coordinates
ant-datamap fold --datamap myfile.datamap --dimensions 3

# Verify each address against the network, output as JSON
ant-datamap extract --address <hex> --verify --json
```

## Library usage

```rust
use ant_datamap::Extractor;
use ant_fold::{fold, unfold};

// Connect and resolve a datamap to its leaf level
let extractor = Extractor::connect().await?;
let datamap = extractor.fetch_datamap("<address-hex>").await?;
let set = extractor.resolve(datamap)?;

// Fold each address into 3D coordinates
for addr in &set.content {
    let coords = fold(addr, 3)?;
    println!("{addr:x} → {coords:?}");
}
```

See the individual crate READMEs for full API docs and CLI reference:

- [`ant-fold` README](ant-fold/README.md)
- [`ant-datamap` README](ant-datamap/README.md)

## Build

```sh
cargo build --workspace
cargo test --workspace
```

## License

MIT — see [LICENSE](LICENSE).
