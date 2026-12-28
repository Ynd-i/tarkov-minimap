#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

// Keep the user's argument tail intact so Python gets Windows quoting rules,
// including a final backslash in a quoted folder name.
static const wchar_t *arguments(void) {
    const wchar_t *s = GetCommandLineW();
    int quoted = 0;
    while (*s && (quoted || (*s != L' ' && *s != L'\t'))) {
        if (*s == L'"') quoted = !quoted;
        s++;
    }
    return s;
}

static int launch(void) {
    static wchar_t folder[32768], python[32768], command[32768];
    DWORD size = GetModuleFileNameW(NULL, folder, 32768);
    if (!size || size >= 32768 || !wcsrchr(folder, L'\\')) {
        fputs("Cannot locate the exporter folder.\n", stderr);
        return 1;
    }
    *wcsrchr(folder, L'\\') = L'\0';
    int exe_len = swprintf(python, 32768, L"%ls\\runtime\\python.exe", folder);
    int cmd_len = swprintf(command, 32768, L"\"%ls\\runtime\\python.exe\" -X utf8 -B -u \"%ls\\app\\export.py\"%ls",
                           folder, folder, arguments());
    if (exe_len < 0 || exe_len >= 32768 || cmd_len < 0 || cmd_len >= 32768) {
        fputs("Path or argument list too long. Extract to a shorter path.\n", stderr);
        return 1;
    }

    STARTUPINFOW startup = {0};
    PROCESS_INFORMATION process;
    startup.cb = sizeof(startup);
    if (!CreateProcessW(python, command, NULL, NULL, TRUE, 0, NULL, NULL, &startup, &process)) {
        fprintf(stderr, "Cannot start the exporter (Windows error %lu). Extract the entire ZIP first.\n",
                GetLastError());
        return 1;
    }
    CloseHandle(process.hThread);
    DWORD code = 1;
    if (WaitForSingleObject(process.hProcess, INFINITE) == WAIT_OBJECT_0)
        GetExitCodeProcess(process.hProcess, &code);
    CloseHandle(process.hProcess);
    return (int)code;
}

int wmain(int argc, wchar_t **argv) {
    DWORD processes[2], mode;
    int interactive = argc == 1 || (argc == 2 && argv[1][0] != L'-');
    int pause = interactive && GetConsoleProcessList(processes, 2) == 1 &&
                GetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), &mode);
    int status = launch();
    if (pause) {
        fputs("\nPress Enter to close.\n", stdout);
        fflush(stdout);
        getchar();
    }
    return status;
}
