//! Streaming analysis of filtered usbmon records; never opens a USB endpoint.
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::OpenOptions,
    io::{self, BufRead, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
const MAX_BYTES: u64 = 65 * 1024 * 1024;
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn unsigned(row: &Value, key: &str, maximum: u64) -> io::Result<u64> {
    row[key]
        .as_u64()
        .filter(|value| *value <= maximum)
        .ok_or_else(|| invalid("USB event has an invalid integer field."))
}
fn timestamp(row: &Value) -> io::Result<f64> {
    row["time_s"]
        .as_f64()
        .filter(|value| value.is_finite())
        .ok_or_else(|| invalid("USB event has no finite timestamp."))
}
fn ack(value: &Value) -> io::Result<bool> {
    let text = value
        .as_str()
        .ok_or_else(|| invalid("USB input prefix must be hexadecimal text."))?;
    if text.len() > 512 {
        return Err(invalid("USB input prefix exceeds the capture limit."));
    }
    // bytes.fromhex permits ASCII whitespace between bytes, never between
    // the two digits of a byte. Include vertical tab as the stable tool does.
    let groups: Vec<_> = text
        .as_bytes()
        .split(|byte| matches!(byte, 0x09..=0x0d | 0x20))
        .collect();
    if groups.iter().any(|group| group.len() % 2 != 0) {
        return Err(invalid("Whitespace cannot split a USB prefix byte."));
    }
    let text: Vec<_> = groups.into_iter().flatten().copied().collect();
    if text.len() > 128 || text.len() % 2 != 0 {
        return Err(invalid(
            "USB input prefix must contain at most 64 hexadecimal bytes.",
        ));
    }
    let mut bytes = Vec::new();
    for pair in text.as_chunks::<2>().0 {
        let digit = |byte: u8| {
            (byte as char)
                .to_digit(16)
                .ok_or_else(|| invalid("Invalid USB prefix hexadecimal digit."))
        };
        bytes.push(
            u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?)
                .map_err(|_| invalid("Invalid USB prefix byte."))?,
        );
    }
    while bytes
        .last()
        .is_some_and(|byte| matches!(byte, 0 | b' ' | b'\r' | b'\n'))
    {
        bytes.pop();
    }
    Ok(bytes == b"seq_png_init_sucess")
}
struct Cycle {
    start: f64,
    mask: Option<f64>,
    submitted: u64,
    completed: u64,
    first: Option<f64>,
    last: Option<f64>,
    errors: Vec<i64>,
    acks: Vec<f64>,
    other: u64,
}
impl Cycle {
    fn value(&self) -> Value {
        json!({"start_time_s":self.start,"mask_time_s":self.mask,"submitted_bytes":self.submitted,"completed_bytes":self.completed,"first_color_data_time_s":self.first,"last_color_completion_time_s":self.last,"bulk_out_errors":self.errors,"ack_times_s":self.acks,"other_bulk_in":self.other})
    }
}
#[derive(Default)]
struct Analyzer {
    frames: Vec<Cycle>,
    counts: BTreeMap<(u64, u64, i64), u64>,
    header: Option<Value>,
    summary: Option<Value>,
}
impl Analyzer {
    fn push(&mut self, row: Value) -> io::Result<()> {
        if !row.is_object() {
            return Err(invalid("USB capture records must be objects."));
        }
        match row["type"].as_str() {
            Some("header") => {
                self.header = Some(row);
                return Ok(());
            }
            Some("summary") => {
                if let Some(value) = row.get("dropped_events") {
                    value
                        .as_u64()
                        .ok_or_else(|| invalid("Dropped event count must be nonnegative."))?;
                }
                self.summary = Some(row);
                return Ok(());
            }
            Some("event") => {}
            _ => return Ok(()),
        }
        let event = row["event"]
            .as_str()
            .filter(|value| matches!(*value, "S" | "C" | "E"))
            .ok_or_else(|| invalid("Unsupported USB event kind."))?;
        let transfer = unsigned(&row, "transfer", 3)?;
        let endpoint = unsigned(&row, "endpoint", 255)?;
        let length = unsigned(&row, "length", u64::from(u32::MAX))?;
        let status = row["status"]
            .as_i64()
            .filter(|value| i32::try_from(*value).is_ok())
            .ok_or_else(|| invalid("USB event has an invalid status."))?;
        let time = timestamp(&row)?;
        if event == "C" {
            *self.counts.entry((transfer, endpoint, status)).or_default() += 1;
        }
        if row["overlay_command"] == 202 {
            self.frames.push(Cycle {
                start: time,
                mask: None,
                submitted: length,
                completed: 0,
                first: None,
                last: None,
                errors: Vec::new(),
                acks: Vec::new(),
                other: 0,
            });
            return Ok(());
        }
        let Some(current) = self.frames.last_mut() else {
            return Ok(());
        };
        if row["overlay_command"] == 208 {
            current.mask = Some(time);
            return Ok(());
        }
        if current.mask.is_some() {
            return Ok(());
        }
        if endpoint == 1 {
            if event == "S" {
                current.submitted += length;
                current.first.get_or_insert(time);
            } else if event == "C" {
                current.completed += length;
                current.last = Some(time);
                if status != 0 {
                    current.errors.push(status);
                }
            }
        }
        if event == "C" && endpoint == 129 && length > 0 {
            if row
                .get("in_prefix_hex")
                .map(ack)
                .transpose()?
                .unwrap_or(false)
            {
                current.acks.push(time);
            } else {
                current.other += 1;
            }
        }
        Ok(())
    }
    fn finish(self) -> Value {
        let complete: Vec<_> = self
            .frames
            .iter()
            .filter(|frame| frame.mask.is_some())
            .collect();
        let reliable = self.summary.as_ref().is_some_and(|row| {
            row["completed"] == true && row["dropped_events"].as_u64().unwrap_or(0) == 0
        });
        json!({"header":self.header,"capture":self.summary,"trace_complete_without_drops":reliable,"complete_color_cycles":complete.len(),"cycles_with_ack":complete.iter().filter(|row| !row.acks.is_empty()).count(),"cycles_without_ack":complete.iter().filter(|row| row.acks.is_empty()).count(),"partial_color_cycles":self.frames.len()-complete.len(),"cycles":complete.iter().map(|row| row.value()).collect::<Vec<_>>(),"completion_counts":self.counts.into_iter().map(|((transfer,endpoint,status),count)| json!({"transfer":transfer,"endpoint":endpoint,"status":status,"count":count})).collect::<Vec<_>>(),"limits":"ACK payload observations are prefixes only. HCD-level evidence, not physical-wire proof. Drop-free capture is required before interpreting absent ACKs; edge cycles are excluded."})
    }
}
pub fn read_report(path: &Path) -> io::Result<Value> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > MAX_BYTES {
        return Err(invalid("USB capture must be a regular file within 65 MiB."));
    }
    let mut stream = io::BufReader::new(file.take(MAX_BYTES + 1));
    let mut line = Vec::new();
    let mut used = 0;
    let mut count = 0;
    let mut analyzer = Analyzer::default();
    loop {
        line.clear();
        let bytes = stream.read_until(b'\n', &mut line)?;
        if bytes == 0 {
            break;
        }
        used += bytes;
        count += 1;
        if used as u64 > MAX_BYTES || line.len() > 128 * 1024 || count > 300_002 {
            return Err(invalid("USB capture exceeds bounded record/byte limits."));
        }
        analyzer.push(
            serde_json::from_slice(&line)
                .map_err(|_| invalid("Invalid or truncated USB capture record."))?,
        )?;
    }
    Ok(analyzer.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thirteen_complete_reports_match_the_independent_python_reference() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/usb-reference.json")).unwrap();
        assert_eq!(cases.len(), 13);
        for case in cases {
            let mut analyzer = Analyzer::default();
            for row in case["records"].as_array().unwrap() {
                analyzer.push(row.clone()).unwrap();
            }
            assert_eq!(analyzer.finish(), case["expected"], "{}", case["name"]);
        }
    }
    #[test]
    fn streaming_reader_refuses_truncated_input_and_symlinks() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("capture.jsonl");
        std::fs::write(&path, b"{\"type\":\"summary\",\"completed\":false}\n").unwrap();
        assert_eq!(
            read_report(&path).unwrap()["trace_complete_without_drops"],
            false
        );
        std::fs::write(&path, b"{\"unfinished\":").unwrap();
        assert!(read_report(&path).is_err());
        let link = root.path().join("capture-link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(read_report(&link).is_err());
    }
    #[test]
    fn partial_cycles_and_capture_loss_never_disappear_from_the_report() {
        let rows = json!([
            {"type":"event","event":"S","endpoint":1,"transfer":3,"status":-115,"length":250,"time_s":1,"overlay_command":202},
            {"type":"event","event":"C","endpoint":1,"transfer":3,"status":0,"length":250,"time_s":2},
            {"type":"event","event":"S","endpoint":1,"transfer":3,"status":-115,"length":250,"time_s":4,"overlay_command":208},
            {"type":"event","event":"S","endpoint":1,"transfer":3,"status":-115,"length":250,"time_s":6,"overlay_command":202},
            {"type":"summary","completed":true,"dropped_events":1}
        ]);
        let mut analyzer = Analyzer::default();
        for row in rows.as_array().unwrap() {
            analyzer.push(row.clone()).unwrap();
        }
        let report = analyzer.finish();
        assert_eq!(report["complete_color_cycles"], 1);
        assert_eq!(report["partial_color_cycles"], 1);
        assert_eq!(report["cycles_without_ack"], 1);
        assert_eq!(report["trace_complete_without_drops"], false);
    }
    #[test]
    fn acknowledgments_match_exact_trim_rules_and_reject_invalid_prefixes() {
        assert!(ack(&json!("7365715f706e675f696e69745f73756365737300200d0a")).unwrap());
        assert!(!ack(&json!("7365715f706e675f696e69745f73756365737309")).unwrap());
        assert!(ack(&json!("xyz")).is_err());
        assert!(ack(&json!("7 3")).is_err());
        assert!(!ack(&json!("73\u{000b}65")).unwrap());
    }
}
