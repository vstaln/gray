cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p relay
cat > relay/Cargo.toml <<'EOF'
[package]
name = "relay"
version = "0.4.1"
edition = "2024"
EOF
mkdir -p relay/src
cat > relay/src/main.rs <<'EOF'
fn main() {
    println!("{}", relay::route::weight("a"));
}
EOF
mkdir -p relay/src
cat > relay/src/lib.rs <<'EOF'
pub mod route;
pub mod table;
EOF
mkdir -p relay/src
cat > relay/src/route.rs <<'EOF'
pub fn pick<'a>(names: &[&'a str]) -> Option<&'a str> {
    names.iter().copied().max_by_key(|n| weight(n))
}

pub fn weight(name: &str) -> u32 {
    name.len() as u32
}
EOF
mkdir -p relay/src
cat > relay/src/table.rs <<'EOF'
pub fn fill() {}
EOF
cd relay
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/relay > ~/.eval-cwd
