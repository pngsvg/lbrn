# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.2.x` | Yes |
| `0.1.x` | No |

## Safety and Resource Guarantees

`lbrn / cutlint` is designed to inspect untrusted user-supplied cut files safely in both native Rust and WebAssembly environments:

- **Memory safety:** All core crates (`crates/lbrn`, `crates/cut-ir`, and `crates/cutlint`) enforce `forbid(unsafe_code)` at compile time and avoid panicking `.unwrap()` or `.expect()` calls in library code.
- **Bounded parsing limits:** XML, `.svg`, and ASCII `.dxf` parsers enforce explicit byte-size, nesting-depth, entity-count, and float-finiteness limits (`NaN` and `Inf` rejection) to mitigate denial-of-service inputs such as XML bombs, deeply nested `<use>` / `INSERT` graphs, or runaway coordinate lists.
- **Local browser execution:** The hosted web viewer processes files locally inside a Web Worker with a strict Content Security Policy and zero third-party network requests.

## Reporting a Vulnerability

Please report security issues privately using GitHub Security Advisories:

[https://github.com/pngsvg/lbrn/security/advisories/new](https://github.com/pngsvg/lbrn/security/advisories/new)

Include the affected crate or component, a minimal reproducing input file or test case if available, and the observed behavior. Please avoid opening public GitHub issues for unpatched security vulnerabilities.
