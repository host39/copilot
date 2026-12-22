//! Real documents through a real reading process.
//!
//! This test binary is its own reading process: with `read-document` it reads its stdin, as the
//! server's program does. With `tests` it runs the tests one after another; with no argument it
//! starts that copy with the environment of an API process.

use std::io::{Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use bytes::Bytes;
use copilot_core::shared::constants::{
    DOCUMENT_MAX_PAGES, DOCUMENT_TEXT_MAX_BYTES, DOCUMENT_XML_MAX_BYTES, SCAN_SIDES_PX,
};
use copilot_core::{DocumentReader, DomainResult, ReadFailure};
use copilot_documents::{ChildReader, READ_DOCUMENT, read_document};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const ENCRYPTED: &[u8] = include_bytes!("files/encrypted.pdf");

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some(READ_DOCUMENT) => read_document(),
        // CI runs the ignored tests on Postgres; there are none here.
        Some("--ignored" | "--list") => ExitCode::SUCCESS,
        _ => {
            tests();
            ExitCode::SUCCESS
        }
    }
}

#[tokio::main]
async fn tests() {
    reads_every_page().await;
    draws_one_page().await;
    names_what_is_wrong_with_a_file().await;
    reads_a_word_file_by_its_headings().await;
    refuses_a_harmful_word_file().await;
    survives_a_file_that_inflates().await;
    survives_a_process_that_hangs_or_crashes().await;
    gives_the_process_no_environment().await;
}

/// A PDF whose pages show these lines. An empty line gives a page without text.
fn pdf(lines: &[&str]) -> Vec<u8> {
    let streams: Vec<Vec<u8>> = lines
        .iter()
        .map(|line| match *line {
            "" => Vec::new(),
            line => format!("BT /F1 12 Tf 72 720 Td ({line}) Tj ET").into_bytes(),
        })
        .collect();
    build(&streams, "")
}

/// A PDF of one page for each content stream; `filter` is added to the stream dictionaries.
fn build(streams: &[Vec<u8>], filter: &str) -> Vec<u8> {
    let kids: Vec<String> = (0..streams.len())
        .map(|index| format!("{} 0 R", 4 + index * 2))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 3 0 R >> >> >>",
            kids.join(" "),
            streams.len()
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    ];
    for (index, stream) in streams.iter().enumerate() {
        let content = 5 + index * 2;
        objects
            .push(format!("<< /Type /Page /Parent 2 0 R /Contents {content} 0 R >>").into_bytes());
        let mut object = format!("<< /Length {}{filter} >>\nstream\n", stream.len()).into_bytes();
        object.extend_from_slice(stream);
        object.extend_from_slice(b"\nendstream");
        objects.push(object);
    }
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for offset in &offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        offsets.len() + 1
    );
    out.extend_from_slice(trailer.as_bytes());
    out
}

/// A zip archive of these parts.
fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        archive
            .start_file(*name, SimpleFileOptions::default())
            .expect("part started");
        archive.write_all(text.as_bytes()).expect("part written");
    }
    archive.finish().expect("archive ended").into_inner()
}

const RELATIONS: &str = r#"<Relationships><Relationship Id="rId1"
    Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"
    Target="word/document.xml"/></Relationships>"#;

/// The styles of a German Word: the ids are translated, the names are not.
const STYLES: &str = r#"<w:styles>
    <w:style w:styleId="berschrift1"><w:name w:val="heading 1"/><w:basedOn w:val="Standard"/></w:style>
    <w:style w:styleId="Kapitel"><w:name w:val="Kapitel"/><w:basedOn w:val="berschrift1"/></w:style>
    <w:style w:styleId="Standard"><w:name w:val="Normal"/></w:style>
    <w:style w:styleId="A"><w:basedOn w:val="B"/></w:style>
    <w:style w:styleId="B"><w:basedOn w:val="A"/></w:style>
</w:styles>"#;

/// A Word file with this body.
fn docx(body: &str) -> Vec<u8> {
    let document =
        format!("<?xml version=\"1.0\"?><w:document><w:body>{body}</w:body></w:document>");
    zip(&[
        ("[Content_Types].xml", "<Types/>"),
        ("_rels/.rels", RELATIONS),
        ("word/document.xml", &document),
        ("word/styles.xml", STYLES),
    ])
}

fn paragraph(style: &str, text: &str) -> String {
    format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn reader() -> ChildReader {
    ChildReader::current().expect("own path")
}

async fn read(bytes: Vec<u8>) -> Result<Vec<String>, ReadFailure> {
    let answer: DomainResult<_> = reader().read(Bytes::from(bytes)).await;
    answer.expect("the process ran")
}

async fn reads_every_page() {
    let mut lines = vec!["Filler"; 40];
    lines[1] = "";
    lines[39] = "The valve closes at 80 degrees.";
    let pages = read(pdf(&lines)).await.expect("readable");
    assert_eq!(pages.len(), 40);
    assert_eq!(pages[0].trim(), "Filler");
    assert_eq!(pages[1].trim(), "");
    assert_eq!(pages[39].trim(), "The valve closes at 80 degrees.");
}

/// A page without text gets a picture: always of the same size, whatever the file claims.
async fn draws_one_page() {
    let black = b"0 g 0 0 612 792 re f".to_vec();
    let file = Bytes::from(build(&[Vec::new(), black], ""));
    let size = |picture: &Bytes| {
        assert!(picture.starts_with(b"\x89PNG"));
        let side = |at: usize| u32::from_be_bytes(picture[at..at + 4].try_into().expect("a side"));
        (side(16), side(20))
    };
    let reader = reader();
    let draw = async |file: &Bytes, page| {
        let picture = reader.picture(file.clone(), page).await;
        picture.expect("the process runs")
    };
    let white = draw(&file, 1).await.expect("a picture");
    let black = draw(&file, 2).await.expect("a picture");
    let longest = u32::from(SCAN_SIDES_PX[0]);
    assert!((longest - 1..=longest).contains(&size(&white).1));
    assert_eq!(size(&white), size(&black));
    assert_ne!(white, black, "the page that was asked for");

    let text = String::from_utf8_lossy(&file);
    let huge = Bytes::from(text.replace("[0 0 612 792]", "[0 0 9999999 9999]"));
    if let Some(picture) = draw(&huge, 1).await {
        assert!(size(&picture).0 <= longest);
    }
    for (file, page) in [
        (file.clone(), 0),
        (file, 3),
        (Bytes::from_static(b"%PDF-1.7 nothing"), 1),
        (Bytes::from_static(ENCRYPTED), 1),
    ] {
        assert_eq!(draw(&file, page).await, None);
    }
}

async fn names_what_is_wrong_with_a_file() {
    let whole = pdf(&["One", "Two"]);
    let cut = whole[..whole.len() / 2].to_vec();
    for damaged in [Vec::new(), b"%PDF-1.7".to_vec(), b"not a pdf".to_vec(), cut] {
        assert_eq!(read(damaged).await, Err(ReadFailure::Damaged));
    }
    assert_eq!(read(pdf(&[])).await, Err(ReadFailure::Damaged), "no page");
    assert_eq!(read(ENCRYPTED.to_vec()).await, Err(ReadFailure::Encrypted));
    let many = vec![""; DOCUMENT_MAX_PAGES + 1];
    assert_eq!(read(pdf(&many)).await, Err(ReadFailure::TooLarge));
}

async fn reads_a_word_file_by_its_headings() {
    let cell = |text: &str| format!("<w:tc>{}</w:tc>", paragraph("Standard", text));
    let body = [
        paragraph("Standard", "Fish &amp; chips&#33;"),
        paragraph("berschrift1", "Washing"),
        "<w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>Cold </w:t></w:r><w:r><w:t>only</w:t></w:r></w:p>"
            .to_owned(),
        format!(
            "<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
            cell("Fabric"),
            cell("Degrees"),
            cell("Wool"),
            cell("30")
        ),
        paragraph("Kapitel", "Drying"),
        "<w:p><w:r><w:t>New</w:t></w:r><w:del><w:r><w:delText>Old</w:delText></w:r></w:del>\
         <mc:AlternateContent><mc:Choice><w:r><w:t> once</w:t></w:r></mc:Choice>\
         <mc:Fallback><w:r><w:t> twice</w:t></w:r></mc:Fallback></mc:AlternateContent>\
         <w:r><w:instrText>FIELD</w:instrText></w:r></w:p>"
            .to_owned(),
        paragraph("A", "Styles in a circle"),
    ];
    let sections = read(docx(&body.concat())).await.expect("readable");
    assert_eq!(
        sections,
        [
            "Fish & chips!\n",
            "# Washing\n- Cold only\nFabric | Degrees\nWool | 30\n",
            "# Drying\nNew once\nStyles in a circle\n",
        ]
    );
    assert_eq!(read(docx("")).await.expect("readable"), [""], "no text");
}

async fn refuses_a_harmful_word_file() {
    let whole = docx(&paragraph("Standard", "One"));
    let relations = |target: &str| RELATIONS.replace("word/document.xml", target);
    let damaged = [
        whole[..whole.len() / 2].to_vec(),
        b"PK\x03\x04".to_vec(),
        zip(&[("word/document.xml", "<w:document/>")]),
        // Only a part of the archive can be named, never a file of the server.
        zip(&[("_rels/.rels", &relations("../../etc/passwd"))]),
        zip(&[("_rels/.rels", &relations("/etc/passwd"))]),
        docx("<w:p><w:r><w:t>&unknown;</w:t></w:r></w:p>"),
        docx("<w:p><w:r><w:t>One</w:r></w:p>"),
        zip(&[
            ("_rels/.rels", RELATIONS),
            (
                "word/document.xml",
                "<!DOCTYPE d [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]>\
                 <w:document><w:p><w:r><w:t>&b;</w:t></w:r></w:p></w:document>",
            ),
        ]),
    ];
    for (index, bytes) in damaged.into_iter().enumerate() {
        assert_eq!(read(bytes).await, Err(ReadFailure::Damaged), "{index}");
    }
    let headings = paragraph("berschrift1", "One").repeat(DOCUMENT_MAX_PAGES + 1);
    assert_eq!(read(docx(&headings)).await, Err(ReadFailure::TooLarge));
    // Deflate makes these a thousand times smaller.
    let text = paragraph("Standard", &"word ".repeat(DOCUMENT_TEXT_MAX_BYTES / 5 + 1));
    let markup = "<w:x/>".repeat(DOCUMENT_XML_MAX_BYTES as usize / 6 + 1);
    let deep = "<w:x>".repeat(DOCUMENT_XML_MAX_BYTES as usize / 5 + 1);
    let bomb = async |text: String| {
        let bytes = docx(&text);
        assert!(bytes.len() < text.len() / 100);
        read(bytes).await.expect_err("not readable")
    };
    let failures: [ReadFailure; 3] = tokio::join!(bomb(text), bomb(markup), bomb(deep)).into();
    assert_eq!(failures, [ReadFailure::TooLarge; 3]);
}

/// 2 GB of spaces behind two filters, in a file of a few kilobytes.
async fn survives_a_file_that_inflates() {
    let bomb = include_bytes!("files/inflates.deflate").to_vec();
    let bytes = build(&[bomb], " /Filter [/FlateDecode /FlateDecode]");
    assert!(bytes.len() < 100_000);
    let started = Instant::now();
    let failure = read(bytes).await.expect_err("not readable");
    assert!(
        matches!(failure, ReadFailure::TooComplex | ReadFailure::Damaged),
        "{failure}"
    );
    assert!(started.elapsed() < Duration::from_secs(60));
}

/// A program that runs `script` in place of the reader.
fn script(directory: &Path, name: &str, script: &str) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("script written");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).expect("executable");
    path
}

async fn survives_a_process_that_hangs_or_crashes() {
    let directory = std::env::temp_dir().join(format!("copilot-documents-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("directory made");
    let pdf = Bytes::from(pdf(&["One"]));
    let too_complex = Ok(Err(ReadFailure::TooComplex));
    let run = async |name: &str, text: &str| {
        ChildReader::new(script(&directory, name, text))
            .with_timeout(Duration::from_millis(500))
            .read(pdf.clone())
            .await
            .map_err(|error| error.to_string())
    };
    assert_eq!(run("hangs", "exec sleep 60").await, too_complex);
    assert_eq!(run("crashes", "kill -SEGV $$").await, too_complex);
    assert_eq!(run("panics", "exit 101").await, too_complex);
    let endless = run("endless", "exec cat /dev/zero").await;
    assert!(
        matches!(
            endless,
            Ok(Err(ReadFailure::TooLarge | ReadFailure::TooComplex))
        ),
        "at most {DOCUMENT_TEXT_MAX_BYTES} bytes are kept"
    );
    let failed = "documents.reader.read.failed".to_owned();
    assert_eq!(run("broken", "exit 1").await, Err(failed));
    let missing = ChildReader::new(directory.join("missing")).read(pdf).await;
    assert!(missing.is_err(), "the server's trouble, not the file's");
    std::fs::remove_dir_all(&directory).expect("directory removed");
}

async fn gives_the_process_no_environment() {
    let directory = std::env::temp_dir().join(format!("copilot-env-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("directory made");
    let program = script(&directory, "env", "cat > /dev/null; /usr/bin/env");
    let inherited = Command::new("/usr/bin/env").output().expect("env runs");
    assert!(!inherited.stdout.is_empty(), "this process has one");
    let answer = ChildReader::new(program).read(Bytes::new()).await;
    let seen = answer.expect("it ran").expect("it answered").join("\n");
    let names: Vec<&str> = seen
        .lines()
        .filter_map(|line| line.split('=').next())
        .filter(|name| !["PWD", "SHLVL", "_", "OLDPWD"].contains(name))
        .collect();
    assert!(names.is_empty(), "{names:?}");
    std::fs::remove_dir_all(&directory).expect("directory removed");
}
