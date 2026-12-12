//! Insert-only LaTeX table and equation designers (ED-02 v1).
//!
//! They build new source in a dialog and insert it at the cursor; existing structures are never
//! rewritten, so comments, macros and unrelated cells cannot be lost.

const MAX: usize = 8;

#[derive(Clone)]
pub(crate) struct TableDesigner {
    pub rows: usize,
    pub cols: usize,
    pub header: bool,
    pub booktabs: bool,
    pub caption: String,
    pub label: String,
    pub cells: Vec<Vec<String>>,
}

impl Default for TableDesigner {
    fn default() -> Self {
        Self { rows: 2, cols: 2, header: true, booktabs: false, caption: String::new(), label: String::new(), cells: vec![vec![String::new(); 2]; 2] }
    }
}

impl TableDesigner {
    /// Grow or shrink the grid, keeping what the user already typed.
    pub fn resize(&mut self, rows: usize, cols: usize) {
        self.rows = rows.clamp(1, MAX);
        self.cols = cols.clamp(1, MAX);
        self.cells.resize(self.rows, Vec::new());
        for row in &mut self.cells {
            row.resize(self.cols, String::new());
        }
    }

    pub fn source(&self) -> String {
        let cols = self.cols.clamp(1, MAX);
        let rows = self.rows.clamp(1, MAX);
        let spec = "l".repeat(cols);
        let mut out = String::new();
        if self.booktabs {
            out.push_str("% Requires \\usepackage{booktabs}\n");
        }
        out.push_str("\\begin{table}[htbp]\n  \\centering\n");
        if !self.caption.trim().is_empty() {
            out.push_str(&format!("  \\caption{{{}}}\n", escape(self.caption.trim())));
        }
        if !self.label.trim().is_empty() {
            // Labels are LaTeX keys, not prose: `:` and `_` are meaningful, so do not escape.
            out.push_str(&format!("  \\label{{{}}}\n", self.label.trim()));
        }
        out.push_str(&format!("  \\begin{{tabular}}{{{spec}}}\n"));
        let (top, middle, bottom) = if self.booktabs { ("\\toprule", "\\midrule", "\\bottomrule") } else { ("\\hline", "\\hline", "\\hline") };
        out.push_str(&format!("    {top}\n"));
        for index in 0..rows {
            if index == 1 && self.header {
                out.push_str(&format!("    {middle}\n"));
            }
            let row = self.cells.get(index);
            let cells: Vec<String> = (0..cols).map(|col| escape(row.and_then(|row| row.get(col)).map(String::as_str).unwrap_or_default())).collect();
            out.push_str(&format!("    {} \\\\\n", cells.join(" & ")));
        }
        out.push_str(&format!("    {bottom}\n  \\end{{tabular}}\n\\end{{table}}\n"));
        out
    }
}

#[derive(Clone, Default)]
pub(crate) struct EquationDesigner {
    pub formula: String,
    pub label: String,
    pub numbered: bool,
}

impl EquationDesigner {
    pub fn source(&self) -> String {
        let formula = self.formula.trim();
        if !self.numbered {
            return format!("\\[\n  {formula}\n\\]\n");
        }
        let mut out = format!("\\begin{{equation}}\n  {formula}\n");
        if !self.label.trim().is_empty() {
            // Labels are LaTeX keys, not prose: `:` and `_` are meaningful, so do not escape.
            out.push_str(&format!("  \\label{{{}}}\n", self.label.trim()));
        }
        out.push_str("\\end{equation}\n");
        out
    }
}

#[derive(Clone, Default)]
pub(crate) struct FigureDesigner {
    pub path: String,
    pub caption: String,
    pub label: String,
    /// 0 full width, 1 half width, 2 natural size.
    pub width: u8,
}

impl FigureDesigner {
    /// The image path when it is a plain project-relative one; absolute paths and `..` are refused.
    pub fn relative_path(&self) -> Option<&str> {
        let path = self.path.trim();
        (!path.is_empty() && std::path::Path::new(path).components().all(|part| matches!(part, std::path::Component::Normal(_)))).then_some(path)
    }

    pub fn source(&self) -> String {
        let option = match self.width {
            0 => "[width=\\linewidth]",
            1 => "[width=0.5\\linewidth]",
            _ => "",
        };
        // \detokenize keeps names with underscores or spaces readable to graphicx.
        let mut out = format!("\\begin{{figure}}[htbp]\n  \\centering\n  \\includegraphics{option}{{\\detokenize{{{}}}}}\n", self.path.trim());
        if !self.caption.trim().is_empty() {
            out.push_str(&format!("  \\caption{{{}}}\n", escape(self.caption.trim())));
        }
        if !self.label.trim().is_empty() {
            out.push_str(&format!("  \\label{{{}}}\n", self.label.trim()));
        }
        out.push_str("\\end{figure}\n");
        out
    }
}

/// Escape text typed into a designer cell so it cannot change the structure it is inserted in.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\textbackslash{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(ch);
            }
            '~' => out.push_str("\\textasciitilde{}"),
            '^' => out.push_str("\\textasciicircum{}"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_source_escapes_cells_and_keeps_the_chosen_shape() {
        let mut designer = TableDesigner { caption: "A & B_1".into(), label: "tab:x".into(), ..Default::default() };
        designer.resize(2, 3);
        designer.cells[0][0] = "Name".into();
        designer.cells[0][1] = "A & B".into();
        designer.cells[1][2] = "50%".into();
        let source = designer.source();
        assert!(source.contains("\\begin{tabular}{lll}"), "{source}");
        assert!(source.contains("\\caption{A \\& B\\_1}"));
        assert!(source.contains("\\label{tab:x}"));
        assert!(source.contains("Name & A \\& B"));
        assert!(source.contains("50\\%"));
        let clipped = TableDesigner { rows: 20, cols: 20, ..Default::default() };
        assert!(clipped.source().contains("\\begin{tabular}{llllllll}"));
    }

    #[test]
    fn figure_source_uses_relative_detokenized_paths() {
        let mut designer = FigureDesigner { path: "figs/plot_1.png".into(), caption: "A & B".into(), label: "fig:x".into(), width: 0 };
        let source = designer.source();
        assert!(source.contains("\\includegraphics[width=\\linewidth]{\\detokenize{figs/plot_1.png}}"), "{source}");
        assert!(source.contains("\\caption{A \\& B}") && source.contains("\\label{fig:x}"));
        designer.width = 2;
        assert!(!designer.source().contains("width="), "natural size omits the option");
        designer.width = 1;
        assert!(designer.source().contains("width=0.5\\linewidth"));
        for outside in ["../outside.png", "/abs.png", "figs/../up.png"] {
            designer.path = outside.into();
            assert!(designer.relative_path().is_none(), "{outside}");
        }
        designer.path = "figs/two words.png".into();
        assert_eq!(designer.relative_path(), Some("figs/two words.png"));
    }

    #[test]
    fn booktabs_and_equation_sources_are_well_formed() {
        let mut table = TableDesigner { header: true, booktabs: true, ..Default::default() };
        table.resize(2, 2);
        let source = table.source();
        assert!(source.starts_with("% Requires \\usepackage{booktabs}"));
        assert!(source.contains("\\toprule") && source.contains("\\midrule") && source.contains("\\bottomrule"));

        let unnumbered = EquationDesigner { formula: "E = mc^2".into(), ..Default::default() };
        assert_eq!(unnumbered.source(), "\\[\n  E = mc^2\n\\]\n");
        let numbered = EquationDesigner { formula: "  x + y  ".into(), label: "eq:sum_{1}".into(), numbered: true };
        assert_eq!(numbered.source(), "\\begin{equation}\n  x + y\n  \\label{eq:sum_{1}}\n\\end{equation}\n");
    }
}
