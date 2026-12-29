// Standalone test. Reads only PE headers, never starts the supplied programs.
#include "xbox-grips.c"
#include <assert.h>
#include <stdio.h>

static IMAGE_NT_HEADERS64 read_headers(const WCHAR *path)
{
    IMAGE_DOS_HEADER dos;
    IMAGE_NT_HEADERS64 nt;
    FILE *f = _wfopen(path, L"rb");
    assert(f);
    assert(fread(&dos, sizeof dos, 1, f) == 1 && dos.e_magic == IMAGE_DOS_SIGNATURE);
    assert(fseek(f, dos.e_lfanew, SEEK_SET) == 0);
    assert(fread(&nt, sizeof nt, 1, f) == 1 && nt.Signature == IMAGE_NT_SIGNATURE);
    fclose(f);
    return nt;
}

static void check_value(const WCHAR *key, WCHAR expected)
{
    WCHAR value[4];
    assert(GetEnvironmentVariableW(key, value, ARRAYSIZE(value)) == 1);
    assert(value[0] == expected);
}

int wmain(int argc, WCHAR **argv)
{
    assert(argc == 5);
    IMAGE_NT_HEADERS64 stock = read_headers(argv[1]);
    IMAGE_NT_HEADERS64 continued = read_headers(argv[2]);
    IMAGE_NT_HEADERS64 tequila = read_headers(argv[3]);
    assert(SetEnvironmentVariableW(L"LARP_DS_HAPTICS", L"1"));
    assert(SetEnvironmentVariableW(L"LARP_DS_TRIGGERS", L"1"));
    HMODULE plugin = LoadLibraryW(argv[4]);
    assert(plugin);
    check_value(L"LARP_DS_HAPTICS", L'1');
    assert(FreeLibrary(plugin));
    assert(configure(L"vodka.exe", &continued));
    assert(configure(L"vodka.exe", &tequila));
    assert(configure(L"vodka-launcher.exe", &stock));
    check_value(L"LARP_DS_HAPTICS", L'1');
    assert(configure(L"VODKA.EXE", &stock));
    check_value(L"LARP_DS_HAPTICS", L'0');
    assert(SetEnvironmentVariableW(L"LARP_DS_HAPTICS", NULL));
    assert(configure(L"vodka.exe", &stock));
    check_value(L"LARP_DS_HAPTICS", L'0');
    check_value(L"LARP_DS_TRIGGERS", L'1');
    puts("PASS: plugin loads, stock 0.9.2 only, auto/on -> off, triggers untouched");
    return 0;
}
