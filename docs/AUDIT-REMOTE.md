# Remote Desktop, materaudit (base 2612fe67)

## F-100 | maintenance | divergent desktop transport
At baseline both editions carried complete copies of `remote_desktop/{rdp,vnc,rdp_input,rdp_clipboard,input,framebuffer,recording,windows_keyboard}.rs`. For example, the Windows handler at windows_keyboard.rs:55 uses InputHandle and the Linux crate's unused Windows copy takes a connection instead. The live Windows crate already has richer system-key and clipboard-status handling. Share the desktop implementation and tests once, preserving native Linux clipboard shortcuts and the SSH audio design note. No UI changes. Cargo checks only; native behavior unverified.
