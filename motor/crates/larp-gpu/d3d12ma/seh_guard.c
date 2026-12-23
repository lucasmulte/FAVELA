// Structured Exception Handling (SEH) guard around host D3D12 shader compiler
// calls (`Create*PipelineState`), `LARP_COMPILER_GUARD`. Compiled as plain C so
// MSVC table-based SEH (`__try`/`__except`) does not conflict with C++
// exception handling (`/EHsc`).
//
// Port of iceboerg00/larp-amd fdfe2bd8 (pull request 584, by Gabriel:
// `crates/larp-gpu/d3d12ma/seh_guard.c`), GPL-3.0-or-later; carried into FAVELA
// on 2026-12-14, narrowed as larp-amd 470523ce narrowed it: only a fault at an
// instruction of AMD's driver shader compiler (`amdxc64.dll`), or a C++
// exception that module throws, is caught. FAVELA (22/12): Intel's too
// (`igc64.dll`, its public Graphics Compiler; `igc-default64.dll` in Arc
// players' reports). A fault anywhere else (our own
// code, the D3D12 runtime, another vendor's driver) still ends the run, so a
// bug of ours inside a pipeline creation is never skipped as a driver fault.
// (`any_module`, for the tests alone: any module but this one.)
#include <stdint.h>
#include <windows.h>

typedef struct LarpSehFault {
    uint32_t code;
    uint32_t access_kind;
    uint64_t address;
    uint64_t access_address;
} LarpSehFault;

#define LARP_CXX_EXCEPTION 0xE06D7363u

static int is_compiler_fault(unsigned int code) {
    switch (code) {
        case EXCEPTION_ACCESS_VIOLATION:
        case EXCEPTION_IN_PAGE_ERROR:
        case EXCEPTION_ILLEGAL_INSTRUCTION:
        case EXCEPTION_PRIV_INSTRUCTION:
        case EXCEPTION_INT_DIVIDE_BY_ZERO:
        case EXCEPTION_ARRAY_BOUNDS_EXCEEDED:
        case EXCEPTION_DATATYPE_MISALIGNMENT:
        case LARP_CXX_EXCEPTION: // Uncaught MSVC C++ exception escaping the driver
            return 1;
        default:
            return 0;
    }
}

static const DWORD MODULE_OF_ADDRESS =
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;

// The module `address` is in (NULL: none).
static HMODULE module_of(const void* address) {
    HMODULE at = NULL;
    if (!address || !GetModuleHandleExW(MODULE_OF_ADDRESS, (LPCWSTR)address, &at)) {
        return NULL;
    }
    return at;
}

// Whether `module` is AMD's or Intel's driver shader compiler, by its file name.
static int is_driver_compiler(HMODULE module) {
    WCHAR path[MAX_PATH];
    DWORD n;
    DWORD i;
    const WCHAR* name = path;
    if (!module) {
        return 0;
    }
    n = GetModuleFileNameW(module, path, MAX_PATH);
    if (n == 0 || n >= MAX_PATH) {
        return 0;
    }
    for (i = 0; i < n; i++) {
        if (path[i] == L'\\' || path[i] == L'/') {
            name = path + i + 1;
        }
    }
    return lstrcmpiW(name, L"amdxc64.dll") == 0 || lstrcmpiW(name, L"igc64.dll") == 0
        || lstrcmpiW(name, L"igc-default64.dll") == 0;
}

// The module a fault belongs to: for a C++ exception the module that threw it
// (`ThrowImageBase`, the fourth parameter on x64), else the faulting instruction's.
static HMODULE faulting_module(unsigned int code, PEXCEPTION_POINTERS ep) {
    if (!ep || !ep->ExceptionRecord) {
        return NULL;
    }
    if (code == LARP_CXX_EXCEPTION) {
        return ep->ExceptionRecord->NumberParameters >= 4
            ? (HMODULE)ep->ExceptionRecord->ExceptionInformation[3]
            : NULL;
    }
    return module_of(ep->ExceptionRecord->ExceptionAddress);
}

static int filter_seh(unsigned int code, PEXCEPTION_POINTERS ep, LarpSehFault* out, int any_module) {
    HMODULE at;
    if (!is_compiler_fault(code)) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    at = faulting_module(code, ep);
    if (any_module) {
        if (code != LARP_CXX_EXCEPTION && (!at || at == module_of((const void*)&filter_seh))) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
    } else if (!is_driver_compiler(at)) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    if (out) {
        out->code = code;
        out->address = (ep && ep->ExceptionRecord)
            ? (uint64_t)(uintptr_t)ep->ExceptionRecord->ExceptionAddress
            : 0;
        if ((code == EXCEPTION_ACCESS_VIOLATION || code == EXCEPTION_IN_PAGE_ERROR)
            && ep && ep->ExceptionRecord && ep->ExceptionRecord->NumberParameters >= 2) {
            out->access_kind = (uint32_t)ep->ExceptionRecord->ExceptionInformation[0];
            out->access_address = (uint64_t)ep->ExceptionRecord->ExceptionInformation[1];
        } else {
            out->access_kind = 0;
            out->access_address = 0;
        }
    }
    return EXCEPTION_EXECUTE_HANDLER;
}

// Invokes `fn(ctx)` inside an SEH frame. Returns 1 on normal return, 0 if a
// driver compiler fault was caught (filling `*fault`). `any_module`: 0 in the
// layer (AMD's and Intel's driver compilers alone), 1 in the tests (any module but this one).
int larp_seh_call(void (*fn)(void*), void* ctx, LarpSehFault* fault, int any_module) {
#if defined(_MSC_VER)
    __try {
        fn(ctx);
        return 1;
    } __except (filter_seh(GetExceptionCode(), GetExceptionInformation(), fault, any_module)) {
        return 0;
    }
#else
    (void)filter_seh;
    (void)fault;
    (void)any_module;
    fn(ctx);
    return 1;
#endif
}
