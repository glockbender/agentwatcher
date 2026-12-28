# Git Bash, where Git runs the gates on Windows, puts its own `link` from coreutils first on PATH.
# In a Visual Studio Developer prompt rustc takes the linker from PATH and gets that one, so the
# Visual Studio linker is named here.
case "$(uname -s)" in
MINGW* | MSYS*)
    if [ -n "${VCToolsInstallDir:-}" ] && [ -z "${CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER:-}" ]; then
        export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="${VCToolsInstallDir}bin\\Host${VSCMD_ARG_HOST_ARCH:-x64}\\${VSCMD_ARG_TGT_ARCH:-x64}\\link.exe"
    fi
    ;;
esac
