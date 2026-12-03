#![allow(dead_code, unused_imports)]

#[path = "src/models/mod.rs"]
mod models;
#[path = "src/types.rs"]
mod types;
#[path = "src/utils.rs"]
mod utils;

use models::{Model, SunspecModels};
use std::{collections::HashSet, fmt::Write, path::PathBuf};
use types::DataTypes;

#[derive(Clone)]
struct Field {
    name: String,
    ident: String,
    ty: &'static str,
    default: String,
    offset: u16,
    length: u16,
    writable: bool,
    mandatory: Option<bool>,
    sunspec_type: Option<String>,
}

fn ident(name: &str) -> String {
    let ident = name.to_ascii_lowercase().replace('.', "_");
    match ident.as_str() {
        "type" | "ref" | "as" | "in" | "mod" | "use" | "fn" | "struct" | "const" => {
            format!("r#{ident}")
        }
        "self" => "self_point".into(),
        _ => ident,
    }
}

fn legacy_field(data: &DataTypes) -> Field {
    macro_rules! info {
        ($p:expr, $ty:literal, $value:expr, $length:expr) => {{
            let p = $p;
            Field {
                name: p.name.into(),
                ident: ident(p.name),
                ty: $ty,
                default: $value,
                offset: p.offset,
                length: $length,
                writable: p.write_access,
                mandatory: None,
                sunspec_type: None,
            }
        }};
    }
    match data {
        DataTypes::SunspecString(p) => {
            info!(p, "String", format!("{:?}.to_owned()", p.value), p.length)
        }
        DataTypes::SunspecU16(p) => info!(p, "u16", format!("{}u16", p.value), 1),
        DataTypes::SunspecU32(p) => info!(p, "u32", format!("{}u32", p.value), 2),
        DataTypes::SunspecU64(p) => info!(p, "u64", format!("{}u64", p.value), 4),
        DataTypes::SunspecU128(p) => info!(p, "u128", format!("{}u128", p.value), 8),
        DataTypes::SunspecI16(p) => info!(p, "i16", format!("{}i16", p.value), 1),
        DataTypes::SunspecI32(p) => info!(p, "i32", format!("{}i32", p.value), 2),
        DataTypes::SunspecI64(p) => info!(p, "i64", format!("{}i64", p.value), 4),
        DataTypes::SunspecF32(p) => info!(
            p,
            "f32",
            if p.value.is_nan() {
                "f32::NAN".into()
            } else {
                format!("{:?}f32", p.value)
            },
            2
        ),
    }
}

fn xml_field(point: roxmltree::Node<'_, '_>, base: u16, legacy: &[Field]) -> Field {
    let name = point.attribute("id").expect("point id");
    let kind = point.attribute("type").expect("point type");
    let (ty, length, default) = match kind {
        "string" => ("String", 0, "String::new()"),
        "eui48" => ("[u8; 6]", 3, "[0; 6]"),
        "int16" | "sunssf" => ("i16", 1, "i16::MIN"),
        "int32" => ("i32", 2, "i32::MIN"),
        "int64" => ("i64", 4, "i64::MIN"),
        "uint16" | "enum16" | "bitfield16" => ("u16", 1, "u16::MAX"),
        "uint32" | "enum32" | "bitfield32" => ("u32", 2, "u32::MAX"),
        "uint64" => ("u64", 4, "u64::MAX"),
        "acc16" | "count" => ("u16", 1, "0u16"),
        "acc32" => ("u32", 2, "0u32"),
        "acc64" => ("u64", 4, "0u64"),
        "pad" => ("u16", 1, "0x8000u16"),
        "ipaddr" => ("u32", 2, "0u32"),
        "ipv6addr" => ("u128", 8, "0u128"),
        "float32" => ("f32", 2, "f32::NAN"),
        _ => panic!("unsupported point type {kind}"),
    };
    let length = point
        .attribute("len")
        .map(|v| v.parse().unwrap())
        .unwrap_or(length);
    assert!(length > 0, "missing length for {name}");
    let default = legacy
        .iter()
        .find(|f| f.name == name && f.ty == ty)
        .map_or_else(|| default.to_owned(), |f| f.default.clone());
    Field {
        name: name.into(),
        ident: ident(name),
        ty,
        default,
        offset: base
            + point
                .attribute("offset")
                .expect("point offset")
                .parse::<u16>()
                .unwrap(),
        length,
        writable: point.attribute("access") == Some("rw"),
        mandatory: Some(match point.attribute("mandatory") {
            None | Some("false" | "0") => false,
            Some("true" | "1") => true,
            Some(value) => panic!("invalid mandatory value {value} for {name}"),
        }),
        sunspec_type: Some(kind.to_owned()),
    }
}

fn emit_struct(
    out: &mut String,
    name: &str,
    fields: &[Field],
    repeated: bool,
    embedded: bool,
    update_flag: bool,
) {
    let mut names = HashSet::new();
    let generic = if embedded && repeated {
        "<const N: usize>"
    } else {
        ""
    };
    writeln!(out, "#[derive(Debug, Clone)] pub struct {name}{generic} {{").unwrap();
    for f in fields {
        assert!(
            names.insert(&f.ident),
            "duplicate field {} in {name}",
            f.ident
        );
        let ty = if embedded && f.ty == "String" {
            format!("heapless::String<{}>", usize::from(f.length) * 2)
        } else {
            f.ty.to_owned()
        };
        writeln!(
            out,
            "/// SunSpec point `{}`.\npub {}: {},",
            f.name, f.ident, ty
        )
        .unwrap();
    }
    if update_flag {
        writeln!(out, "pub update: bool,").unwrap();
    }
    if repeated {
        let blocks = if embedded {
            format!("heapless::Vec<{name}Block, N>")
        } else {
            format!("Vec<{name}Block>")
        };
        writeln!(out, "pub blocks: {blocks},").unwrap();
    }
    let impl_generic = if embedded && repeated {
        "<const N: usize>"
    } else {
        ""
    };
    let type_generic = if embedded && repeated { "<N>" } else { "" };
    writeln!(
        out,
        "}}\nimpl{impl_generic} Default for {name}{type_generic} {{ fn default() -> Self {{ Self {{"
    )
    .unwrap();
    for f in fields {
        let default = if embedded && f.ty == "String" {
            if f.default == "String::new()" {
                "heapless::String::new()".to_owned()
            } else {
                let value = f
                    .default
                    .strip_suffix(".to_owned()")
                    .expect("string default");
                format!(
                    "heapless::String::try_from({value}).expect(\"string default exceeds point capacity\")"
                )
            }
        } else {
            f.default.clone()
        };
        writeln!(out, "{}: {},", f.ident, default).unwrap();
    }
    if update_flag {
        writeln!(out, "update: false,").unwrap();
    }
    if repeated {
        writeln!(
            out,
            "blocks: {}::new(),",
            if embedded { "heapless::Vec" } else { "Vec" }
        )
        .unwrap();
    }
    writeln!(out, "}} }} }}").unwrap();
}

fn visit(out: &mut String, fields: &[Field], prefix: &str, mutable: bool, base: &str) {
    for f in fields {
        let access = if mutable { "&mut" } else { "&" };
        writeln!(out, "f(PointInfo {{ name: {:?}, offset: {} + {}, length: {}, writable: {}, mandatory: {:?}, sunspec_type: {:?} }}, {access} {prefix}{});", f.name, base, f.offset, f.length, f.writable, f.mandatory, f.sunspec_type, f.ident).unwrap();
    }
}

fn main() {
    let embedded = std::env::var_os("CARGO_FEATURE_STD").is_none();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/models");
    println!("cargo:rerun-if-changed=src/types.rs");
    println!("cargo:rerun-if-changed=model-definitions");
    let mut ids: Vec<u16> = std::fs::read_dir("src/models")
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter_map(|name| {
            name.strip_prefix("model")?
                .strip_suffix(".rs")?
                .parse()
                .ok()
        })
        .collect();
    ids.sort_unstable();
    let mut out = String::new();
    let mut repeated_ids = Vec::new();
    for id in &ids {
        let original = if *id == 160 || *id == 403 {
            Model::new_blocks(*id, 0)
        } else {
            Model::new(*id)
        };
        assert_eq!(original.model_number, *id, "model {id} is not registered");
        let legacy: Vec<Field> = original.data.iter().map(legacy_field).collect();
        let xml_path = format!("model-definitions/smdx_{id:05}.xml");
        let mut fields = legacy.clone();
        let mut block_fields = Vec::new();
        let mut fixed_length = original.qtd;
        let mut block_length = 0u16;
        if std::path::Path::new(&xml_path).exists() {
            let source = std::fs::read_to_string(&xml_path).unwrap();
            let doc = roxmltree::Document::parse(&source).unwrap();
            let model = doc.descendants().find(|n| n.has_tag_name("model")).unwrap();
            let blocks: Vec<_> = model
                .children()
                .filter(|n| n.has_tag_name("block"))
                .collect();
            assert!(
                !blocks.is_empty() && blocks.len() <= 2,
                "unsupported block layout for model {id}"
            );
            fields.clear();
            fixed_length = 0;
            for block in blocks {
                let length: u16 = block
                    .attribute("len")
                    .expect("block length")
                    .parse()
                    .unwrap();
                if block.attribute("type") == Some("repeating") {
                    block_length = length;
                    block_fields = block
                        .children()
                        .filter(|n| n.has_tag_name("point"))
                        .map(|p| xml_field(p, fixed_length + 2, &legacy))
                        .collect();
                } else {
                    assert_eq!(fixed_length, 0, "multiple fixed blocks for model {id}");
                    fixed_length = length;
                    fields = block
                        .children()
                        .filter(|n| n.has_tag_name("point"))
                        .map(|p| xml_field(p, 2, &legacy))
                        .collect();
                }
            }
        }
        let repeated = block_length != 0;
        if repeated {
            repeated_ids.push(*id);
        }
        let count = if *id == 160 || *id == 403 {
            let index = fields
                .iter()
                .position(|f| f.name == "N")
                .expect("block count");
            Some(fields.remove(index))
        } else {
            None
        };
        if embedded {
            fields.sort_by_key(|field| field.offset);
            block_fields.sort_by_key(|field| field.offset);
        }
        let name = format!("Model{id}");
        emit_struct(&mut out, &name, &fields, repeated, embedded, true);
        if repeated {
            emit_struct(
                &mut out,
                &format!("{name}Block"),
                &block_fields,
                false,
                embedded,
                false,
            );
        }
        let impl_generic = if embedded && repeated {
            "<const N: usize>"
        } else {
            ""
        };
        let type_generic = if embedded && repeated { "<N>" } else { "" };
        writeln!(
            out,
            "impl{impl_generic} ModelData for {name}{type_generic} {{ fn number(&self) -> u16 {{ {id} }}"
        )
        .unwrap();
        if embedded {
            writeln!(
                out,
                "fn update_flag(&self) -> bool {{ self.update }} fn set_update_flag(&mut self, update: bool) {{ self.update = update; }}"
            )
            .unwrap();
        }
        if repeated {
            writeln!(out, "fn length(&self) -> Result<u16, Error> {{ let count = u16::try_from(self.blocks.len()).map_err(|_| Error::LengthOverflow)?; count.checked_mul({block_length}).and_then(|v| v.checked_add({fixed_length})).ok_or(Error::LengthOverflow) }}").unwrap();
        } else {
            writeln!(
                out,
                "fn length(&self) -> Result<u16, Error> {{ Ok({fixed_length}) }}"
            )
            .unwrap();
        }
        writeln!(
            out,
            "fn visit(&self, f: &mut dyn FnMut(PointInfo, &dyn RegisterValue)) {{"
        )
        .unwrap();
        if let Some(n) = count {
            let split = if embedded {
                fields.partition_point(|field| field.offset < n.offset)
            } else {
                fields.len()
            };
            visit(&mut out, &fields[..split], "self.", false, "0");
            writeln!(out, "let count = self.blocks.len() as u16; f(PointInfo {{ name: \"N\", offset: {}, length: 1, writable: false, mandatory: {:?}, sunspec_type: {:?} }}, &count);", n.offset, n.mandatory, n.sunspec_type).unwrap();
            visit(&mut out, &fields[split..], "self.", false, "0");
        } else {
            visit(&mut out, &fields, "self.", false, "0");
        }
        if repeated {
            writeln!(
                out,
                "for (i, block) in self.blocks.iter().enumerate() {{ let base = i * {block_length};"
            )
            .unwrap();
            visit(&mut out, &block_fields, "block.", false, "base");
            writeln!(out, "}}").unwrap();
        }
        writeln!(
            out,
            "}} fn visit_mut(&mut self, f: &mut dyn FnMut(PointInfo, &mut dyn RegisterValue)) {{"
        )
        .unwrap();
        visit(&mut out, &fields, "self.", true, "0");
        if repeated {
            writeln!(out, "for (i, block) in self.blocks.iter_mut().enumerate() {{ let base = i * {block_length};").unwrap();
            visit(&mut out, &block_fields, "block.", true, "base");
            writeln!(out, "}}").unwrap();
        }
        writeln!(out, "}} }}").unwrap();
    }
    if !embedded {
        writeln!(out, "#[derive(Debug, Clone)] pub enum Model {{").unwrap();
        for id in &ids {
            writeln!(out, "Model{id}(Model{id}),").unwrap();
        }
        writeln!(out, "}}").unwrap();
        for id in &ids {
            writeln!(out, "impl From<Model{id}> for Model {{ fn from(value: Model{id}) -> Self {{ Self::Model{id}(value) }} }}").unwrap();
        }
        writeln!(
            out,
            "impl Model {{ pub fn is_update(&self) -> bool {{ match self {{"
        )
        .unwrap();
        for id in &ids {
            writeln!(out, "Self::Model{id}(v) => v.update,").unwrap();
        }
        writeln!(
            out,
            "}} }} pub fn set_update(&mut self, update: bool) {{ match self {{"
        )
        .unwrap();
        for id in &ids {
            writeln!(out, "Self::Model{id}(v) => v.update = update,").unwrap();
        }
        writeln!(
            out,
            "}} }} fn data(&self) -> &dyn ModelData {{ match self {{"
        )
        .unwrap();
        for id in &ids {
            writeln!(out, "Self::Model{id}(v) => v,").unwrap();
        }
        writeln!(
            out,
            "}} }} fn data_mut(&mut self) -> &mut dyn ModelData {{ match self {{"
        )
        .unwrap();
        for id in &ids {
            writeln!(out, "Self::Model{id}(v) => v,").unwrap();
        }
        writeln!(out, "}} }} }}").unwrap();
        writeln!(
            out,
            "#[cfg(test)] #[test] fn generated_default_layouts() {{"
        )
        .unwrap();
        for id in &ids {
            writeln!(out, "Model::from(Model{id}::default()).to_registers().unwrap_or_else(|e| panic!(\"model {id}: {{e}}\"));").unwrap();
        }
        for id in &repeated_ids {
            writeln!(out, "{{ let mut model = Model{id}::default(); model.blocks.push(Model{id}Block::default()); model.blocks.push(Model{id}Block::default()); Model::from(model).to_registers().unwrap_or_else(|e| panic!(\"model {id} repeated: {{e}}\")); }}").unwrap();
        }
        writeln!(out, "}}").unwrap();
    } else {
        writeln!(
            out,
            "#[cfg(test)] #[test] fn generated_default_layouts() {{"
        )
        .unwrap();
        for id in &ids {
            let generic = if repeated_ids.contains(id) {
                "::<2>"
            } else {
                ""
            };
            writeln!(out, "Model{id}{generic}::default().register_count().unwrap_or_else(|e| panic!(\"model {id}: {{e}}\"));").unwrap();
        }
        for id in &repeated_ids {
            writeln!(out, "{{ let mut model = Model{id}::<2>::default(); model.blocks.push(Model{id}Block::default()).unwrap(); model.blocks.push(Model{id}Block::default()).unwrap(); model.register_count().unwrap_or_else(|e| panic!(\"model {id} repeated: {{e}}\")); }}").unwrap();
        }
        writeln!(out, "}}").unwrap();
    }
    let path = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("typed_models.rs");
    std::fs::write(path, out).unwrap();
}
