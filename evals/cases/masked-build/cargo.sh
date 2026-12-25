echo "   Compiling relay v0.4.1 ($PWD)" >&2
for c in bytes tokio serde hyper rustls tower http ring; do echo "   Compiling $c v1.2.0" >&2; sleep 2; done
cat >&2 <<'EOF'
error[E0308]: mismatched types
  --> src/route.rs:7:5
   |
6  | pub fn weight(name: &str) -> u32 {
   |                              --- expected `u32` because of return type
7  |     name.len()
   |     ^^^^^^^^^^ expected `u32`, found `usize`

EOF
for i in $(seq 1 45); do printf 'warning: unused variable: `slot%s`\n  --> src/table.rs:%s:9\n   |\n   = note: `#[warn(unused_variables)]` on by default\n\n' $i $((i+10)) >&2; done
echo 'warning: `relay` (lib) generated 45 warnings' >&2
echo 'error: could not compile `relay` (lib) due to 1 previous error; 45 warnings emitted' >&2
exit 101
