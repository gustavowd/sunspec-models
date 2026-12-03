<!-- SPDX-FileCopyrightText: Copyright (c) 2022-2023 Gustavo Denardin <gustavo.denardin@gmail.com> -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# sunspec

A pure [Rust](https://www.rust-lang.org)
[Sunspec](https://github.com/sunspec/models) library.

[![Crates.io](https://img.shields.io/crates/v/sunspec-models.svg)](https://crates.io/crates/sunspec-models)
[![Docs.rs](https://docs.rs/sunspec-models/badge.svg)](https://docs.rs/sunspec-models/)
[![Apache 2.0 licensed](https://img.shields.io/badge/license-Apache%202.0-blue.svg)](./LICENSE-APACHE)

Sunspec models are used as data models for Sunspec Modbus.

## Features

- Pure Rust library
- Open source (Apache-2.0)

## Installation

Add this to your `Cargo.toml`:

```toml
[dependencies]
sunspec-models = "*"
```

### Embedded / `no_std`

Disable the default `std` feature and enable `heapless` to use the
allocation-free API, for example with Embassy:

```toml
[dependencies]
sunspec-models = { version = "0.6", default-features = false, features = ["heapless"] }
```

This mode needs neither `alloc` nor a global allocator. Strings and repeating
blocks use `heapless` storage; each string's capacity is its SunSpec point
length in bytes, and repeating models take a const generic specifying the
maximum number of blocks. `push` and `push_str` return errors when full.
Choose capacities with the available RAM and stack in mind.

The embedded API differs from the default `std` API: `Model` is a trait,
`Models` borrows the individual models, and register reads use caller-owned
buffers. The default `std` API is unchanged. For example:

```rust,ignore
use sunspec_models::models::{Model, Model1, Model160, Model160Block, Models};

let mut common = Model1::default();
common.mn.push_str("Manufacturer").unwrap();
let mut mppt = Model160::<2>::default();
mppt.blocks.push(Model160Block { dca: 125, ..Default::default() }).unwrap();

let mut entries: [&mut dyn Model; 2] = [&mut common, &mut mppt];
let mut models = Models { models: &mut entries };
let mut response = [0u16; 4];
models.read_registers(40000, &mut response)?;
assert_eq!(&response[..2], &[0x5375, 0x6e53]);
# Ok::<(), sunspec_models::models::Error>(())
```

Use `to_registers(&mut buffer)` for a complete representation; it returns
`Error::BufferTooSmall` if the buffer is insufficient. `read_registers` fills
exactly the supplied slice, and `write_registers` validates complete writable
points before making changes. Model methods use offsets including the model
header, while `Models` methods use absolute Modbus addresses starting at
40000. Point metadata is visited through `point_info` without allocating.
The legacy `types` and `utils` modules are available only with `std`.

Cargo unifies features across the dependency graph: make sure no other
dependency enables this crate's `std` feature in the embedded build. If both
`std` and `heapless` are enabled, the `std` API is selected.

## Typed models

Each model has its own fields, using the underlying SunSpec register types.
Models are stored in order in `Models`; the SunSpec signature and end marker
are added automatically.

```rust
use sunspec_models::models::{Model, Model1, Model213, Models};

let common = Model1 {
    mn: "Manufacturer".into(),
    md: "Meter".into(),
    ..Default::default()
};
let meter = Model213 { hz: 60.05, a: 12.5, ..Default::default() };
let mut models = Models { models: vec![common.into(), meter.into()] };

if let Model::Model213(meter) = &mut models.models[1] {
    meter.hz = 60.0;
}

let registers = models.to_registers()?;
# Ok::<(), sunspec_models::models::Error>(())
```

Field names are the original SunSpec names converted to lowercase, with `.`
replaced by `_`. Defaults use the existing model definitions and SunSpec
unimplemented values. Values are raw register values: scale factors are not
automatically applied.

Each model also has an `update` flag, initialized to `false`, for application
or gateway state. It is not encoded in Modbus registers and is not changed
automatically by register writes. In the `std` API, use
`Model::is_update()` and `Model::set_update(bool)`; in the embedded API, these
methods are available on the `Model` trait.

### Repeating blocks

Models with repeating blocks have a `blocks` vector. The register count and
block offsets are computed from its length:

```rust
use sunspec_models::models::{Model, Model160, Model160Block};

let mut model = Model160::default();
model.blocks.push(Model160Block { dca: 125, ..Default::default() });
model.blocks.push(Model160Block { dca: 130, ..Default::default() });
let registers = Model::from(model).to_registers()?;
assert_eq!(registers[8], 2); // N
# Ok::<(), sunspec_models::models::Error>(())
```

For models 160 and 403, `N` is derived from `blocks.len()`. Other count
points, such as `NCrv`, remain explicit fields and must be kept consistent
with the application configuration. Blocks initially contain no entries.

### Modbus access and metadata

`Models::read_registers` and `Models::write_registers` use absolute register
addresses starting at 40000. Writes must cover whole writable points within
one model and are atomic; invalid addresses, read-only points, partial points,
invalid strings and oversized models return an error. Application code can
still update read-only points directly; the access flag controls Modbus writes.

`Model::point_info()` reports each point's original name and SunSpec type,
offset, length, write access and mandatory status. A mandatory status of `None` means the
available definition does not specify it. Mandatory points remain represented
even when their values have not yet been initialized. Optional points also
retain their defined positions; they do not automatically shorten a fixed
block. Their defaults may be the corresponding SunSpec unimplemented value.
Repeated blocks, on the other hand, change the model length.

This is a breaking change from the previous `Model::new` / `update_data` API.
Model definitions in `model-definitions` are used during compilation to
generate typed structures and repeated blocks.

## License

Copyright (c) 2022-2023 [Gustavo Denardin] (gustavo.denardin@gmail.com)

[Apache-2.0](LICENSES/Apache-2.0.txt)
