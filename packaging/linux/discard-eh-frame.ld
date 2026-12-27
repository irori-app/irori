/* Discard DWARF unwind tables on stripped Linux panic=abort release builds.
 *
 * Even with `-C force-unwind-tables=no`, fat/thin LTO merges the prebuilt
 * Rust sysroot libstd bitcode's module-level `uwtable` metadata flag,
 * causing LLVM to emit `.eh_frame` FDEs for every function (~8 MiB).
 * Irori's Linux binaries compile with `panic = "abort"` and link zero
 * static C++ exception-throwing code, so `.eh_frame` is never consulted at
 * runtime. Keep `[profile.profiling]` and `panic = "unwind"` test profiles
 * off this script so DWARF stack walking and `#[should_panic]` tests keep
 * working.
 */
SECTIONS {
  /DISCARD/ : {
    *(.eh_frame)
    *(.eh_frame_hdr)
    *(.gcc_except_table)
    *(.gcc_except_table.*)
  }
} INSERT AFTER .text;
