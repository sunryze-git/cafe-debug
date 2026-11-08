# Changes for the toolkit

This is MochaPayload 20260419-100518, altered for the Wii U debug toolkit. The unaltered sources are
the commit "Import MochaPayload 20260419-100518" of this repository.

- `source/ios_kernel/source/instant_patches_common.h`: added `TOOLKIT_TEXT_START` and
  `TOOLKIT_TEXT_LENGTH`, a region past the end of `MCP_CUSTOM_TEXT_START`.
- `source/ios_exploit.c`: in `use_stroopwafel()`, map `TOOLKIT_TEXT_START`/`TOOLKIT_TEXT_LENGTH` with
  `Stroopwafel_MapMemory`, right after the existing MCP custom text mapping.
- `source/ios_kernel/source/instant_patches.c`: in the non-Stroopwafel path, map the same region with
  `_iosMapSharedUserExecution`, right after the existing MCP custom text mapping.

Only the files above changed.
