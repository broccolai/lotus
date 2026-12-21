// Optional x64 diagnostic. No service, auto-start, network or arbitrary PID mode.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <dbghelp.h>
#include <shlobj.h>
#include <cstdio>
#include <filesystem>
#include <string>
#include <intrin.h>
#pragma comment(lib, "dbghelp.lib")
#pragma comment(lib, "user32.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "ole32.lib")

namespace fs = std::filesystem;
static_assert(sizeof(void*) == 8);

static bool write_dump(HANDLE process, const DEBUG_EVENT& e, const fs::path& path) {
    HANDLE thread = OpenThread(THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, FALSE, e.dwThreadId);
    if (!thread) return false;
    CONTEXT context{};
    context.ContextFlags = CONTEXT_ALL;
    bool valid = GetProcessIdOfThread(thread) == e.dwProcessId && GetThreadContext(thread, &context);
    CloseHandle(thread);
    if (!valid) return false;
    // The debuggee remains stopped at its unhandled exception until ContinueDebugEvent.
    EXCEPTION_RECORD record = e.u.Exception.ExceptionRecord;
    record.ExceptionRecord = nullptr;
    EXCEPTION_POINTERS pointers{ &record, &context };
    MINIDUMP_EXCEPTION_INFORMATION info{ e.dwThreadId, &pointers, FALSE };
    HANDLE file = CreateFileW(path.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_NEW,
                              FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) return false;
    bool ok = MiniDumpWriteDump(process, e.dwProcessId, file, MiniDumpNormal, &info, nullptr, nullptr);
    CloseHandle(file);
    if (!ok) DeleteFileW(path.c_str());
    return ok;
}

static int observe(HANDLE process, const fs::path& output, const fs::path& stop) {
    DWORD pid = GetProcessId(process);
    if (!pid || WaitForSingleObject(process, 0) != WAIT_TIMEOUT || !DebugActiveProcess(pid)) return 2;
    if (!DebugSetProcessKillOnExit(FALSE)) {
        DebugActiveProcessStop(pid);
        return 3;
    }
    bool initial = true;
    int result = 4;
    for (;;) {
        if (GetFileAttributesW(stop.c_str()) != INVALID_FILE_ATTRIBUTES) {
            result = 0;
            break;
        }
        DEBUG_EVENT e{};
        if (!WaitForDebugEvent(&e, 500)) {
            if (GetLastError() == ERROR_SEM_TIMEOUT) continue;
            break;
        }
        DWORD disposition = DBG_CONTINUE;
        bool done = false, ready = false;
        switch (e.dwDebugEventCode) {
        case CREATE_PROCESS_DEBUG_EVENT:
            if (e.u.CreateProcessInfo.hFile) CloseHandle(e.u.CreateProcessInfo.hFile);
            break;
        case LOAD_DLL_DEBUG_EVENT:
            if (e.u.LoadDll.hFile) CloseHandle(e.u.LoadDll.hFile);
            break;
        case EXCEPTION_DEBUG_EVENT:
            if (initial && e.u.Exception.dwFirstChance &&
                e.u.Exception.ExceptionRecord.ExceptionCode == EXCEPTION_BREAKPOINT) {
                initial = false;
                ready = true;
            } else {
                disposition = DBG_EXCEPTION_NOT_HANDLED;
                if (!e.u.Exception.dwFirstChance) {
                    result = write_dump(process, e, output) ? 0 : 5;

                    done = true;
                }
            }
            break;
        case EXIT_PROCESS_DEBUG_EVENT:
            result = 0;
            done = true;
            break;
        }
        if (!ContinueDebugEvent(e.dwProcessId, e.dwThreadId, disposition)) break;
        if (ready) {
            printf("Watching Lotus desktop PID %lu\n", pid);
            fflush(stdout);
        }
        if (done) break;
    }
    DebugActiveProcessStop(pid);
    return result;
}

int wmain(int argc, wchar_t** argv) {
    if (argc != 2 || IsUserAnAdmin()) return 1;
    std::wstring mode(argv[1]);
    PWSTR local = nullptr;
    if (FAILED(SHGetKnownFolderPath(FOLDERID_LocalAppData, 0, nullptr, &local))) return 1;
    fs::path root(local);
    CoTaskMemFree(local);
    auto dir = root / L"Lotus" / L"crashes" / L"monitor";
    fs::create_directories(dir);
    auto stop = dir / L"stop";
    if (mode == L"--stop") {
        HANDLE file = CreateFileW(stop.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_NEW, 0, nullptr);
        if (file == INVALID_HANDLE_VALUE) return 1;
        CloseHandle(file);
        return 0;
    }
    if (mode != L"--watch" && mode != L"--check") return 1;
    HANDLE lock = CreateFileW((dir / L"monitor.lock").c_str(), GENERIC_WRITE, 0,
                              nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (lock == INVALID_HANDLE_VALUE) return 1;

    HWND shell = GetShellWindow();
    DWORD pid = 0;
    if (!shell || GetPropW(shell, L"Lotus.DesktopView.Ready") != shell ||
        !GetWindowThreadProcessId(shell, &pid)) return 1;
    HANDLE process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | SYNCHRONIZE, FALSE, pid);
    if (!process) return 1;
    wchar_t path[MAX_PATH];
    DWORD length = MAX_PATH;
    if (!QueryFullProcessImageNameW(process, 0, path, &length)) return 1;
    fs::path exe(path);
    auto install = root / L"Programs" / L"Lotus";
    if (exe.filename() != L"lotus-shell.exe" ||
        (exe.parent_path() != install && exe.parent_path().parent_path() != install / L"releases")) return 1;
    if (GetShellWindow() != shell) return 1;
    if (mode == L"--check") {
        printf("Verified Lotus desktop PID %lu (no attachment)\n", pid);
        return 0;
    }
    if (fs::exists(stop) && !DeleteFileW(stop.c_str())) return 1;
    for (int i = 1; i <= 3; i++) {
        auto output = dir / (L"desktop-" + std::to_wstring(i) + L".dmp");
        if (!fs::exists(output)) {
            int result = observe(process, output, stop);
            if (result == 0 && fs::exists(output)) printf("Local dump saved in slot %d\n", i);
            CloseHandle(process);
            CloseHandle(lock);
            return result;
        }
    }
    fprintf(stderr, "All three dump slots are occupied.\n");
    return 1;
}
