/**
 * Ensures the 16 precompiled DXBC `.cso` HLSL shaders required by
 * `gpui_renderer_d3d11-0.3.0` exist on machines without the Windows SDK (`fxc.exe`).
 *
 * Uses Windows' built-in `d3dcompiler_47.dll` (`D3DCompileFromFile`) via a tiny
 * C wrapper compiled with MinGW `gcc`.
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { resolveShadersDir } from "./target-dir.js";

const REQUIRED_CSOS = [
  "quad_vs.cso",
  "quad_ps.cso",
  "opaque_quad_vs.cso",
  "opaque_quad_ps.cso",
  "shadow_vs.cso",
  "shadow_ps.cso",
  "path_tile_vs.cso",
  "path_tile_ps.cso",
  "underline_vs.cso",
  "underline_ps.cso",
  "monochrome_sprite_vs.cso",
  "monochrome_sprite_ps.cso",
  "subpixel_sprite_vs.cso",
  "subpixel_sprite_ps.cso",
  "polychrome_sprite_vs.cso",
  "polychrome_sprite_ps.cso",
];

const COMPILE_HLSL_C = `#include <windows.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

typedef struct ID3DBlobVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(void*, void*, void**);
    ULONG (STDMETHODCALLTYPE *AddRef)(void*);
    ULONG (STDMETHODCALLTYPE *Release)(void*);
    void* (STDMETHODCALLTYPE *GetBufferPointer)(void*);
    SIZE_T (STDMETHODCALLTYPE *GetBufferSize)(void*);
} ID3DBlobVtbl;
typedef struct ID3DBlob { ID3DBlobVtbl *lpVtbl; } ID3DBlob;
typedef HRESULT (WINAPI *PFN_D3DCompileFromFile)(
    LPCWSTR, const void*, void*, LPCSTR, LPCSTR, UINT, UINT, ID3DBlob**, ID3DBlob**
);

static const char *MODULES[8] = {
    "quad", "opaque_quad", "shadow", "path_tile",
    "underline", "monochrome_sprite", "subpixel_sprite", "polychrome_sprite"
};
static const char *STAGES[2][2] = {{"vertex", "vs"}, {"fragment", "ps"}};

int main(int argc, char **argv) {
    if (argc < 3) return 1;
    HMODULE dll = LoadLibraryA("d3dcompiler_47.dll");
    if (!dll) { fprintf(stderr, "Missing d3dcompiler_47.dll\\n"); return 1; }
    PFN_D3DCompileFromFile compile = (PFN_D3DCompileFromFile)GetProcAddress(dll, "D3DCompileFromFile");
    if (!compile) return 1;
    wchar_t wpath[1024];
    MultiByteToWideChar(CP_UTF8, 0, argv[1], -1, wpath, 1024);
    CreateDirectoryA(argv[2], NULL);
    UINT flags = (1u << 15);
    for (int m = 0; m < 8; m++) {
        for (int s = 0; s < 2; s++) {
            char entry[128], profile[16], out_path[1024];
            snprintf(entry, sizeof(entry), "%s_%s", MODULES[m], STAGES[s][0]);
            snprintf(profile, sizeof(profile), "%s_4_1", STAGES[s][1]);
            snprintf(out_path, sizeof(out_path), "%s\\\\%s_%s.cso", argv[2], MODULES[m], STAGES[s][1]);
            ID3DBlob *code = NULL, *errs = NULL;
            HRESULT hr = compile(wpath, NULL, (void*)1, entry, profile, flags, 0, &code, &errs);
            if (hr != 0 || !code) {
                fprintf(stderr, "FAILED %s (%s) hr=0x%08lX\\n", entry, profile, (unsigned long)hr);
                if (errs) {
                    fprintf(stderr, "%.*s\\n", (int)errs->lpVtbl->GetBufferSize(errs), (char*)errs->lpVtbl->GetBufferPointer(errs));
                    errs->lpVtbl->Release(errs);
                }
                return 2;
            }
            if (errs) errs->lpVtbl->Release(errs);
            FILE *f = fopen(out_path, "wb");
            if (!f) { code->lpVtbl->Release(code); return 3; }
            fwrite(code->lpVtbl->GetBufferPointer(code), 1, code->lpVtbl->GetBufferSize(code), f);
            fclose(f);
            code->lpVtbl->Release(code);
        }
    }
    return 0;
}
`;

function findShadersHlsl() {
  const cargoHome = process.env.CARGO_HOME || path.join(os.homedir(), ".cargo");
  const srcRoot = path.join(cargoHome, "registry", "src");
  if (!fs.existsSync(srcRoot)) return null;
  for (const dir of fs.readdirSync(srcRoot)) {
    const candidate = path.join(srcRoot, dir, "gpui_renderer_d3d11-0.3.0", "src", "shaders.hlsl");
    if (fs.existsSync(candidate)) return candidate;
  }
  return null;
}

export function ensureGpuiShaders() {
  const outDir = resolveShadersDir();
  const allPresent = REQUIRED_CSOS.every((f) => fs.existsSync(path.join(outDir, f)));
  if (allPresent) return outDir;

  const hlsl = findShadersHlsl();
  if (!hlsl) {
    throw new Error(
      "gpui_renderer_d3d11-0.3.0/src/shaders.hlsl bulunamadı (önce `cargo fetch` çalıştırın)."
    );
  }
  const buildRoot = path.dirname(outDir);
  fs.mkdirSync(buildRoot, { recursive: true });
  const cPath = path.join(buildRoot, "compile_hlsl.c");
  const exePath = path.join(buildRoot, "compile_hlsl.exe");
  if (!fs.existsSync(exePath)) {
    fs.writeFileSync(cPath, COMPILE_HLSL_C, "utf8");
    const cc = spawnSync("gcc", ["-O2", cPath, "-o", exePath], { stdio: "inherit" });
    if ((cc.status ?? 1) !== 0) {
      throw new Error("HLSL derleyici sarmalayıcısı (gcc) derlenemedi.");
    }
  }
  fs.mkdirSync(outDir, { recursive: true });
  const run = spawnSync(exePath, [hlsl, outDir], { stdio: "inherit" });
  if ((run.status ?? 1) !== 0) {
    throw new Error("GPUI D3D11 HLSL shader derlemesi başarısız oldu.");
  }
  return outDir;
}

if (import.meta.url === `file://${process.argv[1].replace(/\\/g, "/")}`) {
  console.log("[LD FDPI] GPUI shaders ready:", ensureGpuiShaders());
}
