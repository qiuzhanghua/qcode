#!/usr/bin/env bash
# Type-check the platform-gated code this host cannot compile natively.
#
# Why this exists: a change to a shared signature (`Sandbox::with_roots` grew an
# `OutsideRoots` parameter) silently broke `crates/qcode/tests/sandbox_roots.rs`
# — a file behind `#![cfg(windows)]`. On Linux that file is not compiled at all,
# so `cargo test --workspace` stayed green and the breakage was pushed. The
# cross-check below caught it on the first run.
#
# What this is *not*: a replacement for the `macos-latest` and `windows-latest`
# CI jobs. Those compile (and, on macOS, run) the real backends. This is the
# cheap local gate that fails in seconds instead of waiting for a runner, and
# the reason it is worth having locally is that agents and developers work on
# one OS and push to all three.
#
# `cargo check` needs no linker, so a foreign target only needs its std
# installed (`rustup target add <triple>`). The triples below are the ones
# `build-for-release` actually ships, so this checks the real thing rather than
# a lookalike: there are no `cfg(target_env)` gates in this workspace, which is
# what would make `windows-gnullvm` differ from `windows-msvc` here.
#
# CI 不跑这个脚本（ADR-0114）。`x86_64-apple-darwin` 在 CI 里改由 macos-latest
# 直接 `cargo check --target`（宿主就是 Apple，覆盖面 17/17，见 ci.yml）；
# windows 两个 triple 仍只在装了 llvm-mingw 的本机跑，CI 上由 windows-build
# 原生覆盖 x86_64。
set -o pipefail

# Shipping triples, from `build-for-release` (windows) and the release matrix
# (darwin). Order matters only for readability.
#
# Arguments override this list, which is for a developer machine that has the
# cross compilers installed. CI does not run this script: covering the Windows
# cfg gates means compiling the bundled C dependencies (`libsqlite3-sys`,
# `aws-lc-sys`) for a foreign target, which needs the llvm-mingw toolchain, and
# `windows-build` on a real Windows runner covers the same gates natively.
# The per-target preflight below says which compiler is missing instead of
# letting a build script panics about it.
#
# 名单里的 windows 是 `*-gnullvm`，而 release.yml 在 Windows 上编的是 `*-msvc`
# （`build-for-release.ps1 -Target x86_64-pc-windows-msvc`）——Linux 宿主只能
# 交叉检查 gnullvm。两者在本仓库等价：全树没有 `cfg(target_env)` 门控（上面说的）。
#
# Note on the aarch64 triples: a C build script (`cc-rs`) needs the matching
# cross compiler, e.g. `aarch64-w64-mingw32-clang` for windows-gnullvm. The
# release environment has llvm-mingw (`build-for-release` requires it).
#
# Note on the darwin triples: there is no C compiler for them on a Linux host and
# no package that provides one, so these used to be listed here but unauthorised
# by any toolchain — `cargo check` died in `libsqlite3-sys`. Zig carries the macOS
# SDK and emits Mach-O, so `zig-cc-darwin.sh` drives it and both triples now check
# (see `apple_zig_target`). What still cannot be checked here is `qcode-gui` and
# `qcode`: `gpui-pre-apple`'s build script only runs on an Apple **host**. The
# script prints that exclusion rather than quietly testing 15 of 17 crates.
SHIPPED=(
    x86_64-pc-windows-gnullvm
    aarch64-pc-windows-gnullvm
    aarch64-apple-darwin
    x86_64-apple-darwin
)

if (($# > 0)); then
    TARGETS=("$@")
else
    TARGETS=("${SHIPPED[@]}")
fi

sysroot=$(rustc --print sysroot)
native=$(rustc -vV | sed -n 's/^host: //p')

# The C compiler a target's build scripts will ask `cc-rs` for, when it needs one
# that the host's own compiler is not. Only the mingw triples have a name this
# script can predict; anything else is left to fail on its own terms.
#
# Without this preflight, `cargo check` dies deep inside a build script:
#
#   thread 'main' panicked at aws-lc-sys-0.46.0/builder/cc_builder.rs:722:
#   Failed to compile jitterentropy: ToolNotFound: failed to find tool
#   "x86_64-w64-mingw32-clang": No such file or directory (os error 2)
#
# That message names one C library out of several and says nothing about the
# toolchain being missing, which reads like a bug in this repository.
cross_cc() {
    case "$1" in
        *-pc-windows-gnullvm) printf '%s-w64-mingw32-clang' "${1%%-*}" ;;
        *) return 1 ;;
    esac
}

# Apple targets are the third case: there is no `cc` for them on a Linux host and
# no package that provides one, but **zig carries the macOS SDK** (libSystem
# stubs, headers) and emits Mach-O objects, which is everything `cargo check`
# needs. Verified working for `libsqlite3-sys` and `aws-lc-sys` (the latter builds
# a lot of `.S` assembly) on both darwin triples.
apple_zig_target() {
    case "$1" in
        aarch64-apple-darwin) printf 'aarch64-macos' ;;
        x86_64-apple-darwin) printf 'x86_64-macos' ;;
        *) return 1 ;;
    esac
}

status=0
checked=0
# Two reasons to skip, kept apart because the fix differs: one needs
# `rustup target add`, the other needs a compiler on PATH.
missing_std=()
missing_cc=()
# Targets that were checked, but not over the whole workspace. Silence here would
# turn "the gate ran" into an unfalsifiable claim, which is the failure this
# script exists to prevent.
partial=()

for target in "${TARGETS[@]}"; do
    if [[ $target == "$native" ]]; then
        continue
    fi
    # Without the target's std, cargo fails with a wall of text about
    # `can't find crate for core`. Detect it directly and say what to run.
    if [[ ! -d $sysroot/lib/rustlib/$target ]]; then
        missing_std+=("$target")
        continue
    fi
    # A target whose C build scripts need a cross compiler we do not have would
    # fail on the first bundled C library — `libsqlite3-sys`, `aws-lc-sys` — in
    # a message that does not mention the toolchain. Say it here instead.
    if cc=$(cross_cc "$target") && ! command -v "$cc" >/dev/null 2>&1; then
        missing_cc+=("$target (needs $cc)")
        continue
    fi
    extra=()
    if zig_target=$(apple_zig_target "$target"); then
        if ! command -v zig >/dev/null 2>&1; then
            missing_cc+=("$target (needs zig, which carries the macOS C SDK)")
            continue
        fi
        # Absolute: cc-rs resolves the tool itself, and a relative path with a
        # slash is reported as "failed to find tool scripts/... (os error 2)".
        here=$(cd "$(dirname "$0")" && pwd)
        key=${target//-/_}
        export ZIG_CC_TARGET="$zig_target"
        export "CC_$key=$here/zig-cc-darwin.sh"
        export "CXX_$key=$here/zig-cxx-darwin.sh"
        export "AR_$key=zig ar"
        # `qcode-gui` — and `qcode`, which depends on it — cannot be compiled for
        # an Apple target from a non-Apple host, and no flag changes that:
        # `gpui-pre-apple`'s build script is
        #
        #     fn main() {
        #         #[cfg(any(target_os = "macos", target_os = "ios"))]
        #         apple_build::run();
        #     }
        #
        # and a build script is compiled for the **host**. On Linux `main` is
        # empty, so `stitched_shaders.metal` is never generated and the Apple-only
        # `include_str!(concat!(env!("OUT_DIR"), "/stitched_shaders.metal"))`
        # fails. Excluding the pair keeps 15 of 17 crates covered instead of none.
        extra=(--exclude qcode-gui --exclude qcode)
        partial+=("$target (all crates except qcode-gui and qcode: gpui needs a macOS host)")
    fi
    echo "==> cargo check --target $target"
    if ! cargo check --workspace --all-targets "${extra[@]}" --target "$target"; then
        status=1
        # A type error makes clippy pointless; skip it for this target.
        checked=$((checked + 1))
        continue
    fi
    # `check` only catches type errors. **Lints are per-crate and per-cfg too**, and
    # a lint that only fires on the foreign target is just as invisible locally as
    # a type error: `std::io::Error::new(ErrorKind::Other, ..)` is
    # `io_other_error` on every platform, but the branch it lived in was
    # `#[cfg(windows)]`, so macOS clippy never saw it and Windows CI went red
    # twice (v0.11.0 for real type errors, then again for this lint).
    echo "==> cargo clippy --target $target"
    if ! cargo clippy --workspace --all-targets "${extra[@]}" --target "$target" -- -D warnings; then
        status=1
    fi
    checked=$((checked + 1))
done

if ((${#missing_std[@]} > 0)); then
    printf '\nnot checked (target std not installed): %s\n' "${missing_std[*]}"
    printf 'install with: rustup target add %s\n' "${missing_std[*]}"
    # No rustup here is not an accident to report: the development machines use
    # a plain distribution (cot), where the std has to be unpacked into the
    # sysroot by hand. Point at the script that does it instead of leaving the
    # `rustup` line above as the only answer.
    if ! command -v rustup >/dev/null 2>&1; then
        printf 'this machine has no rustup; use scripts/install-rust-std.sh <triple> <rust-std-*.tar.xz>\n'
    fi
fi

if ((${#missing_cc[@]} > 0)); then
    printf '\nnot checked (no cross C compiler on PATH):\n'
    printf '  %s\n' "${missing_cc[@]}"
    printf 'install llvm-mingw and put its bin/ on PATH — the bundled C\n'
    printf 'dependencies (`libsqlite3-sys`, `aws-lc-sys`) are compiled with it.\n'
fi

if ((${#partial[@]} > 0)); then
    printf '\nchecked, but not over the whole workspace:\n'
    printf '  %s\n' "${partial[@]}"
    printf 'The macOS host job in `ci.yml` covers what this cannot; see ADR-0095.\n'
fi

if ((checked == 0)); then
    # A silently-empty loop is the failure mode this whole script exists to
    # avoid: a green line that tested nothing. Say so and fail, because "I
    # checked the other platforms" must not be an unfalsifiable claim.
    echo "error: no non-native target was checked; nothing was verified" >&2
    exit 1
fi

echo
if ((status == 0)); then
    echo "cross-check: $checked target(s) type-check"
else
    echo "cross-check: failures above" >&2
fi
exit "$status"
