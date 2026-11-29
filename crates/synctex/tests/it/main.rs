use std::{fs, path::PathBuf};

use typesetcraft_synctex::SyncIndex;

#[test]
fn reads_a_real_latexmk_synctex_file_when_present() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample/hello");
    let synctex = root.join("main.synctex.gz");
    if !synctex.is_file() {
        // The sample is built on demand; parser unit tests still cover the format.
        return;
    }
    let bytes = fs::read(&synctex).expect("read sample synctex");
    let mut index = SyncIndex::parse(&bytes).expect("parse sample synctex");
    index.resolve_inputs(&root);
    assert!(index.page_count() > 0);
    assert!(index.record_count() > 0);

    let main = root.join("main.tex");
    let point = index.forward(&main, 14).expect("forward lookup");
    assert_eq!(point.page, 1);
    let inverse = index.inverse(point.page, point.x, point.y).expect("inverse lookup");
    assert!(inverse.line >= 12 && inverse.line <= 16, "line {}", inverse.line);
}
