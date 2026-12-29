// Optional G7 Pro / Xbox workaround for the stock VODKA 0.9.2 Win64 build.
// Load before gameinput::haptics::apply_asked. Its Off branch skips patch_gain,
// leaving Haptics_XBOX_Gain in place. The trigger path is independent.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

static BOOL is_stock_vodka(const WCHAR *name, const IMAGE_NT_HEADERS64 *nt)
{
    return lstrcmpiW(name, L"vodka.exe") == 0 &&
           nt->Signature == IMAGE_NT_SIGNATURE &&
           nt->FileHeader.Machine == IMAGE_FILE_MACHINE_AMD64 &&
           nt->FileHeader.TimeDateStamp == 0x6B2C1375 &&
           nt->OptionalHeader.Magic == IMAGE_NT_OPTIONAL_HDR64_MAGIC &&
           nt->OptionalHeader.SizeOfImage == 0x053CF000 &&
           nt->OptionalHeader.AddressOfEntryPoint == 0x00B0D450;
}

static BOOL configure(const WCHAR *name, const IMAGE_NT_HEADERS64 *nt)
{
    if (!is_stock_vodka(name, nt))
        return TRUE;
    // Process environment only. Do not change the launcher, SDL or LT/RT.
    return SetEnvironmentVariableW(L"LARP_DS_HAPTICS", L"0");
}

BOOL WINAPI DllMain(HINSTANCE dll, DWORD reason, LPVOID reserved)
{
    (void)dll;
    (void)reserved;
    if (reason != DLL_PROCESS_ATTACH)
        return TRUE;

    WCHAR path[1024];
    DWORD len = GetModuleFileNameW(NULL, path, ARRAYSIZE(path));
    if (!len || len >= ARRAYSIZE(path))
        return TRUE;
    while (len && path[len - 1] != L'\\' && path[len - 1] != L'/')
        --len;
    const BYTE *base = (const BYTE *)GetModuleHandleW(NULL);
    if (!base)
        return TRUE;
    const IMAGE_DOS_HEADER *dos = (const IMAGE_DOS_HEADER *)base;
    if (dos->e_magic != IMAGE_DOS_SIGNATURE || dos->e_lfanew <= 0)
        return TRUE;
    return configure(path + len, (const IMAGE_NT_HEADERS64 *)(base + dos->e_lfanew));
}
