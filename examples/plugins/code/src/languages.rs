use std::path::{Path, PathBuf};

pub struct Language {
    pub name: &'static str,
    endings: &'static [(&'static str, &'static str)],
    marks: &'static [&'static str],
    pub servers: &'static [&'static [&'static str]],
    pub hint: &'static str,
}

pub const LANGUAGES: [Language; 5] = [
    Language {
        name: "Rust",
        endings: &[("rs", "rust")],
        marks: &["Cargo.toml"],
        servers: &[&["rust-analyzer"]],
        hint: "rustup component add rust-analyzer",
    },
    Language {
        name: "Python",
        endings: &[("py", "python"), ("pyi", "python")],
        marks: &["pyproject.toml", "setup.py", "requirements.txt"],
        servers: &[
            &["basedpyright-langserver", "--stdio"],
            &["pyright-langserver", "--stdio"],
            &["pylsp"],
        ],
        hint: "npm install -g pyright",
    },
    Language {
        name: "TypeScript",
        endings: &[
            ("ts", "typescript"),
            ("tsx", "typescriptreact"),
            ("js", "javascript"),
            ("jsx", "javascriptreact"),
            ("mts", "typescript"),
            ("cts", "typescript"),
            ("mjs", "javascript"),
            ("cjs", "javascript"),
        ],
        marks: &["tsconfig.json", "jsconfig.json", "package.json"],
        servers: &[&["typescript-language-server", "--stdio"]],
        hint: "npm install -g typescript-language-server typescript",
    },
    Language {
        name: "Go",
        endings: &[("go", "go")],
        marks: &["go.work", "go.mod"],
        servers: &[&["gopls"]],
        hint: "go install golang.org/x/tools/gopls@latest",
    },
    Language {
        name: "C++",
        endings: &[
            ("c", "c"),
            ("h", "c"),
            ("cc", "cpp"),
            ("cpp", "cpp"),
            ("cxx", "cpp"),
            ("hpp", "cpp"),
            ("hh", "cpp"),
        ],
        marks: &["compile_commands.json", "CMakeLists.txt", "Makefile"],
        servers: &[&["clangd"]],
        hint: "see clangd.llvm.org",
    },
];

pub fn names() -> Vec<&'static str> {
    LANGUAGES.iter().map(|language| language.name).collect()
}

pub fn of(file: &Path) -> Option<(&'static Language, &'static str)> {
    let ending = file.extension()?.to_str()?.to_lowercase();
    LANGUAGES.iter().find_map(|language| {
        let (_, id) = language.endings.iter().find(|(one, _)| *one == ending)?;
        Some((language, *id))
    })
}

impl Language {
    pub fn root(&self, start: &Path) -> PathBuf {
        let home = std::env::home_dir();
        let above: Vec<&Path> = start.ancestors().collect();
        let top = above.iter().position(|folder| folder.join(".git").exists());
        let inside = &above[..top.map_or(above.len().min(7), |top| top + 1)];
        let marked = inside
            .iter()
            .rev()
            .find(|folder| home.as_deref() != Some(folder) && self.marked(folder));
        marked
            .copied()
            .or(top.map(|top| above[top]))
            .unwrap_or(start)
            .into()
    }

    pub fn marked(&self, folder: &Path) -> bool {
        self.marks.iter().any(|mark| folder.join(mark).exists())
    }

    pub fn first_file(&self, root: &Path) -> Option<(PathBuf, &'static str)> {
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            let mut entries: Vec<_> = std::fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .collect();
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.file_name()));
            for entry in entries.iter().rev().filter(|entry| entry.path().is_file()) {
                if let Some((language, id)) = of(&entry.path())
                    && language.name == self.name
                {
                    return Some((entry.path(), id));
                }
            }
            folders.extend(entries.into_iter().filter_map(|entry| {
                let name = entry.file_name();
                let skip = name.to_string_lossy().starts_with('.')
                    || ["node_modules", "target", "vendor"]
                        .iter()
                        .any(|one| *one == name);
                (!skip && entry.file_type().ok()?.is_dir()).then(|| entry.path())
            }));
        }
        None
    }
}
