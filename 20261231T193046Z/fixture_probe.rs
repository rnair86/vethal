use std::fs;

use vethal_core::split::split_file;

fn escape_json(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn main() {
    let dir = std::env::args().nth(1).expect("fixture dir");
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.ends_with(".rs")
        })
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    println!("[");
    for (index, entry) in entries.iter().enumerate() {
        let path = entry.path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let source = fs::read_to_string(&path).unwrap();
        let rel = format!("rust/{name}");
        let output = split_file(&rel, &source);
        print!("{{\"file\":\"{}\",\"pieces\":[", escape_json(&name));
        for (piece_index, piece) in output.pieces.iter().enumerate() {
            if piece_index > 0 {
                print!(",");
            }
            let info = &piece.info;
            let opt_str = |value: &Option<String>| match value {
                Some(text) => format!("\"{}\"", escape_json(text)),
                None => "null".to_string(),
            };
            let opt_u32 = |value: Option<u32>| match value {
                Some(number) => number.to_string(),
                None => "null".to_string(),
            };
            print!(
                "{{\"symbol\":{},\"tail\":{},\"trait\":{},\"kind\":\"{}\",\"start\":{},\"end\":{},\"def\":{},\"part\":{},\"part_count\":{},\"tokens\":{},\"code\":\"{}\"}}",
                opt_str(&info.symbol_name),
                opt_str(&info.symbol_tail),
                opt_str(&info.trait_name),
                info.chunk_kind,
                info.start_line,
                info.end_line,
                opt_u32(info.def_line),
                opt_u32(info.part),
                opt_u32(info.part_count),
                info.token_count,
                escape_json(&piece.code),
            );
        }
        print!("]}}");
        if index + 1 < entries.len() {
            println!(",");
        } else {
            println!();
        }
    }
    println!("]");
}
