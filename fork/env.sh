# Source before building the fork: cargo needs Zig 0.16 (ghostty) and libclang (bindgen).
# Paths are derived from this checkout when tools/ is present; you can still override ZIG and
# LIBCLANG_PATH in your environment.
if [ -z "${BASH_SOURCE:-}" ]; then
    _herdr_env_self="$0"
else
    _herdr_env_self="${BASH_SOURCE[0]}"
fi
_repo_dir="$(cd "$(dirname "$_herdr_env_self")/.." && pwd)"

if [ -z "${ZIG:-}" ]; then
    _zig="$(ls "$_repo_dir"/tools/zig-*/zig.exe 2>/dev/null | head -n 1)"
    if [ -n "$_zig" ]; then export ZIG="$_zig"; fi
fi
if [ -z "${LIBCLANG_PATH:-}" ]; then
    _clang="$_repo_dir/tools/pylibclang/clang/native"
    if [ -d "$_clang" ]; then export LIBCLANG_PATH="$_clang"; fi
fi
unset _herdr_env_self _repo_dir _zig _clang
