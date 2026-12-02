use crate::bundles::{find_probe, run_build};
use anyhow::{Result, bail};
use std::{collections::BTreeMap, fs};
use wasmparser::{
    BinaryReader, CustomSectionReader, DataSectionReader, ImportSectionReader, Name,
    NameSectionReader, Parser, Payload, TypeRef,
};

const DATA_PREVIEW_BYTES: usize = 60;
const TOP_DATA_SEGMENTS: usize = 15;
const TOP_FUNCTIONS_LIMIT: usize = 35;
const MAX_FUNC_NAME_LEN: usize = 95;
const PERCENT_SCALE: f64 = 100.0;

#[derive(Default)]
struct WasmAnatomy {
    num_imported_funcs: u32,
    func_sizes: Vec<(u32, usize)>,
    names: BTreeMap<u32, String>,
    data_segments: Vec<(usize, usize, String)>,
    section_sizes: BTreeMap<&'static str, usize>,
    func_idx: u32,
}

impl WasmAnatomy {
    fn parse(bytes: &[u8]) -> Self {
        let mut anatomy = Self::default();

        for payload in Parser::new(0).parse_all(bytes) {
            let Ok(payload) = payload else { break };
            anatomy.record_payload(payload);
        }

        anatomy
    }

    fn add_section_size(&mut self, name: &'static str, size: usize) {
        *self.section_sizes.entry(name).or_default() += size;
    }

    fn record_payload(&mut self, payload: Payload<'_>) {
        if let Some((name, size)) = simple_section_size(&payload) {
            self.add_section_size(name, size);

            return;
        }

        match payload {
            Payload::ImportSection(reader) => self.record_imports(reader),
            Payload::CodeSectionStart { size, .. } => {
                self.add_section_size("Code", size as usize);
                self.func_idx = self.num_imported_funcs;
            }
            Payload::CodeSectionEntry(body) => {
                self.func_sizes.push((self.func_idx, body.range().len()));
                self.func_idx += 1;
            }
            Payload::DataSection(reader) => self.record_data_segments(reader),
            Payload::CustomSection(reader) => self.record_custom_section(reader),
            _ => {}
        }
    }

    fn record_imports(&mut self, reader: ImportSectionReader<'_>) {
        self.add_section_size("Import", reader.range().len());

        for import in reader.into_iter().flatten() {
            if matches!(import.ty, TypeRef::Func(_)) {
                self.num_imported_funcs += 1;
            }
        }
    }

    fn record_data_segments(&mut self, reader: DataSectionReader<'_>) {
        self.add_section_size("Data", reader.range().len());

        for (index, segment) in reader.into_iter().enumerate() {
            let Ok(segment) = segment else { continue };
            let preview = format_segment_preview(segment.data);
            self.data_segments
                .push((index, segment.data.len(), preview));
        }
    }

    fn record_custom_section(&mut self, reader: CustomSectionReader<'_>) {
        self.add_section_size("Custom", reader.data().len());

        if reader.name() != "name" {
            return;
        }

        let name_reader =
            NameSectionReader::new(BinaryReader::new(reader.data(), reader.data_offset()));

        for item in name_reader.into_iter().flatten() {
            if let Name::Function(map) = item {
                collect_function_names(map, &mut self.names);
            }
        }
    }
}

fn simple_section_size(payload: &Payload<'_>) -> Option<(&'static str, usize)> {
    match payload {
        Payload::TypeSection(reader) => Some(("Type", reader.range().len())),
        Payload::FunctionSection(reader) => Some(("Function", reader.range().len())),
        Payload::TableSection(reader) => Some(("Table", reader.range().len())),
        Payload::MemorySection(reader) => Some(("Memory", reader.range().len())),
        Payload::GlobalSection(reader) => Some(("Global", reader.range().len())),
        Payload::ExportSection(reader) => Some(("Export", reader.range().len())),
        Payload::ElementSection(reader) => Some(("Element", reader.range().len())),
        _ => None,
    }
}

fn format_segment_preview(data: &[u8]) -> String {
    data.iter()
        .take(DATA_PREVIEW_BYTES)
        .map(|&byte| {
            if byte.is_ascii_graphic() || byte == b' ' {
                byte as char
            } else {
                '.'
            }
        })
        .collect()
}

fn collect_function_names(map: wasmparser::NameMap<'_>, names: &mut BTreeMap<u32, String>) {
    for naming in map.into_iter().flatten() {
        names.insert(naming.index, naming.name.to_string());
    }
}

fn print_sections(section_sizes: &BTreeMap<&'static str, usize>) {
    println!("Sections:");

    for (section, size) in section_sizes {
        println!("  {section:<10}: {size:>9} bytes");
    }
}

fn print_data_segments(segments: &mut [(usize, usize, String)]) {
    println!("\nData segments ({}):", segments.len());
    segments.sort_by_key(|entry| std::cmp::Reverse(entry.1));

    for (idx, size, preview) in segments.iter().take(TOP_DATA_SEGMENTS) {
        println!("  seg[{idx:>2}]: {size:>8} bytes | {preview}");
    }
}

fn print_top_functions(func_sizes: &mut [(u32, usize)], names: &BTreeMap<u32, String>) {
    func_sizes.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    let total_code: usize = func_sizes.iter().map(|(_, size)| *size).sum();

    println!(
        "\nTop 35 functions by code size (total {} funcs, {} code bytes):",
        func_sizes.len(),
        total_code
    );

    for (idx, size) in func_sizes.iter().take(TOP_FUNCTIONS_LIMIT) {
        let name = names.get(idx).map_or("<unnamed>", String::as_str);
        let pct = (*size as f64 / total_code.max(1) as f64) * PERCENT_SCALE;
        let short = if name.len() > MAX_FUNC_NAME_LEN {
            &name[..MAX_FUNC_NAME_LEN]
        } else {
            name
        };

        println!("  {size:>7} B ({pct:>5.2}%) | {short}");
    }
}

pub(crate) fn analyze_probe(probe_id: &str) -> Result<()> {
    let spec = find_probe(probe_id)?;

    if !spec.is_wasm {
        bail!("--analyze only supports WASM probes");
    }

    let path = run_build(spec, "wasm-inspect")?;
    let bytes = fs::read(&path)?;
    let mut anatomy = WasmAnatomy::parse(&bytes);

    println!(
        "=== WASM Anatomy: {probe_id} ({} bytes unstripped) ===",
        bytes.len()
    );
    print_sections(&anatomy.section_sizes);
    print_data_segments(&mut anatomy.data_segments);
    print_top_functions(&mut anatomy.func_sizes, &anatomy.names);

    Ok(())
}
