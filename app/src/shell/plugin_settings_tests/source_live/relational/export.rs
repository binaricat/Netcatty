//! Round-trip original V1 export/import on the disposable MySQL fixtures.
//! Only the native file dialog response is simulated. Both files are private.
use super::*;
use std::io::Read;
use std::path::Path;

const LABEL: &str = "中文,\"甲\" & <乙>";

fn query(page: &mut Live<'_>, sql: &str) {
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    page.wait(sql, |all| {
        all.iter().any(|n| n.text == sql) && all.iter().any(|n| n.text.ends_with(" cols"))
    });
}

fn save(page: &mut Live<'_>, format: &'static str, dest: Option<&Path>) {
    click(page.ui, "plugin-button-Export");
    page.text("Export XLSX");
    click(page.ui, format);
    wait_for(page.ui, |ui| ui.cx.did_prompt_for_new_path());
    page.ui
        .cx
        .simulate_new_path_selection(|_| dest.map(Path::to_owned));
    page.wait("export menu closed", |nodes| {
        !nodes.iter().any(|n| n.kind == "Popover")
    });
    if let Some(dest) = dest {
        wait_for(page.ui, |_| dest.is_file());
    }
}

fn choose(page: &mut Live<'_>, file: Option<&Path>) {
    page.text("Choose CSV, JSON, SQL, or XLSX file");
    click(page.ui, "plugin-button-Choose File...");
    wait_for(page.ui, |ui| ui.cx.did_prompt_for_paths());
    page.ui.cx.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.multiple && !opts.directories);
        file.map(|path| vec![path.to_owned()])
    });
}

pub(super) fn roundtrip(page: &mut Live<'_>) {
    let dir = tempfile::tempdir().unwrap();
    let xlsx = dir.path().join("query.xlsx");
    let csv = dir.path().join("rows.csv");
    query(page, &format!("SELECT 7 AS id, '{LABEL}' AS title"));
    page.text(LABEL);
    save(page, "plugin-button-Export XLSX", None);
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    save(page, "plugin-button-Export XLSX", Some(&xlsx));
    {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&xlsx).unwrap()).unwrap();
        assert!(zip.by_name("xl/workbook.xml").is_ok());
        let mut xml = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("<t>id</t>") && xml.contains("<t>title</t>"));
        assert!(xml.contains(">7<") && xml.contains("中文,&quot;甲&quot; &amp; &lt;乙&gt;"));
    }
    for (i, path) in [&xlsx, &csv].into_iter().enumerate() {
        open(page, None, None);
        click(page.ui, "plugin-button-Import");
        page.text("Import Data");
        if i == 0 {
            choose(page, None);
            page.wait("cancelled import picker", |nodes| {
                nodes
                    .iter()
                    .any(|n| n.text == "Choose File..." && n.props["disabled"] != true)
            });
        }
        choose(page, Some(path));
        page.text("Column Mapping (1 rows parsed)");
        page.text("Import 1 Rows");
        click(page.ui, "plugin-button-Import 1 Rows");
        page.wait("import finished", |all| {
            !all.iter().any(|n| n.text == "Import Data") && all.iter().any(|n| n.text == LABEL)
        });
        if i == 0 {
            save(page, "plugin-button-Export CSV", Some(&csv));
            assert_eq!(
                std::fs::read_to_string(&csv).unwrap(),
                "\u{feff}id,title\r\n7,\"中文,\"\"甲\"\" & <乙>\""
            );
        }
        close_table(page);
        query(
            page,
            &format!("SELECT CONCAT('read{i}:', title) AS result FROM gpui_sample WHERE id=7"),
        );
        page.text(&format!("read{i}:{LABEL}"));
        query(page, "DELETE FROM gpui_sample WHERE id=7");
        query(
            page,
            &format!("SELECT CONCAT('empty{i}:', COUNT(*)) AS result FROM gpui_sample"),
        );
        page.text(&format!("empty{i}:0"));
    }
    eprintln!(
        "export: XLSX and CSV contents, cancelled pickers, reimports and SQL cleanup verified"
    );
}
