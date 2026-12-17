//! Native clients use different formats. Preserve newlines, delimiters,
//! repeated column labels and the distinction between NULL and empty strings.
use super::QueryResult;
use quick_xml::{escape::unescape, events::Event, Reader};

const INVALID: &str = "Could not decode the result. Try a single text query.";

pub(super) fn parse(
    bytes: &[u8],
    postgres: bool,
    limit: usize,
    null: &str,
) -> Result<QueryResult, String> {
    let mut result = QueryResult {
        columns: Vec::new(),
        rows: Vec::new(),
        truncated: false,
        message: String::new(),
    };
    if postgres {
        csv(bytes, &mut result, limit, null)?;
    } else {
        xml(bytes, &mut result, limit)?;
    }
    result.message = if result.truncated {
        format!("Showing the first {limit} rows.")
    } else if result.rows.is_empty() {
        "Statement completed. No rows returned.".into()
    } else if result.rows.len() == 1 {
        "1 row returned.".into()
    } else {
        format!("{} rows returned.", result.rows.len())
    };
    Ok(result)
}

fn xml_text(text: &str) -> Result<String, String> {
    Ok(unescape(text).map_err(|_| INVALID)?.into_owned())
}

fn xml(bytes: &[u8], out: &mut QueryResult, limit: usize) -> Result<(), String> {
    let mut reader = Reader::from_reader(bytes);
    let mut row = Vec::new();
    loop {
        let event = reader.read_event().map_err(|_| INVALID)?;
        match event {
            Event::Start(ref field) | Event::Empty(ref field)
                if field.name().as_ref() == "field" =>
            {
                if out.rows.is_empty() {
                    let name = field
                        .try_get_attribute("name")
                        .map_err(|_| INVALID)?
                        .ok_or(INVALID)?;
                    out.columns.push(xml_text(&name.value)?);
                }
                if matches!(event, Event::Empty(_)) {
                    let nil = field
                        .try_get_attribute("xsi:nil")
                        .map_err(|_| INVALID)?
                        .is_some();
                    row.push(if nil { None } else { Some(String::new()) });
                } else {
                    let value = reader.read_text(field.name()).map_err(|_| INVALID)?;
                    row.push(Some(xml_text(&value)?));
                }
            }
            Event::End(tag) if tag.name().as_ref() == "row" => {
                if out.rows.len() == limit {
                    out.truncated = true;
                    break;
                }
                out.rows.push(std::mem::take(&mut row));
            }
            Event::End(tag) if tag.name().as_ref() == "resultset" && !out.rows.is_empty() => break,
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

fn csv(bytes: &[u8], out: &mut QueryResult, limit: usize, null: &str) -> Result<(), String> {
    let mut input = bytes.iter().copied().peekable();
    let mut row = Vec::new();
    while input.peek().is_some() {
        if out.rows.len() == limit {
            out.truncated = true;
            break;
        }
        let mut field = Vec::new();
        let quoted = input.next_if_eq(&b'"').is_some();
        if quoted {
            loop {
                match input.next().ok_or(INVALID)? {
                    b'"' if input.next_if_eq(&b'"').is_none() => break,
                    c => field.push(c),
                }
            }
        } else {
            while let Some(c) = input.next_if(|c| !matches!(c, b',' | b'\n' | b'\r')) {
                field.push(c);
            }
        }
        if row.len() >= 4096 {
            return Err(INVALID.into());
        }
        row.push(if field == null.as_bytes() {
            None
        } else {
            Some(String::from_utf8_lossy(&field).into_owned())
        });
        match input.next() {
            Some(b',') => continue,
            Some(b'\r') => {
                input.next_if_eq(&b'\n');
            }
            Some(b'\n') | None => {}
            _ => return Err(INVALID.into()),
        }
        if out.columns.is_empty() {
            out.columns = row.drain(..).map(Option::unwrap_or_default).collect();
        } else {
            if row.len() != out.columns.len() {
                return Err(INVALID.into());
            }
            out.rows.push(std::mem::take(&mut row));
        }
    }
    Ok(())
}
