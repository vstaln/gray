cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p studio
cat > studio/Cargo.toml <<'EOF'
[workspace]
members = ["crates/*"]
EOF
mkdir -p studio/crates/desktop
cat > studio/crates/desktop/Cargo.toml <<'EOF'
[package]
name = "studio-desktop"
version = "0.4.1"
edition = "2024"
EOF
mkdir -p studio/crates/desktop/src
cat > studio/crates/desktop/src/main.rs <<'EOF'
mod menu;
mod sidebar;
mod store;

fn main() {
    let mut store = store::Store::default();
    menu::SessionMenu::new().click(&mut store, 1);
    println!("{}", sidebar::rows(&store).len());
}
EOF
mkdir -p studio/crates/desktop/src
cat > studio/crates/desktop/src/menu.rs <<'EOF'
use crate::store::Store;

pub struct SessionMenu {
    pub label: &'static str,
}

impl SessionMenu {
    pub fn new() -> Self {
        Self { label: "Hide" }
    }

    pub fn click(&self, store: &mut Store, id: u64) {
        store.hide(id);
    }
}
EOF
mkdir -p studio/crates/desktop/src
cat > studio/crates/desktop/src/store.rs <<'EOF'
#[derive(Default)]
pub struct Store {
    pub sessions: Vec<u64>,
    pub hidden: Vec<u64>,
}

impl Store {
    pub fn hide(&mut self, id: u64) {
        self.sessions.retain(|s| *s != id);
        self.hidden.push(id);
    }
}
EOF
mkdir -p studio/crates/desktop/src
cat > studio/crates/desktop/src/sidebar.rs <<'EOF'
use crate::store::Store;

pub fn rows(store: &Store) -> Vec<String> {
    let mut rows: Vec<String> = store.sessions.iter().map(|s| format!("Session {s}")).collect();
    if !store.hidden.is_empty() {
        rows.push(format!("Hidden ({})", store.hidden.len()));
    }
    rows
}
EOF
cd studio
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/studio > ~/.eval-cwd
