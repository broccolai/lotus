Adapted from [Nickel](https://github.com/shortontech/nickel/tree/5f17016f6c281feedef607075aedf5bb7b0abd32) under MIT or Apache-2.0. Lotus embeds the Windows host in its supervisor, forwards desktop events, reserves Win+Z, and reads verified offline symbols only. The embedded host excludes TouchKeyboardExperienceManager and GamingOverlayExperienceManager before controller startup. It indexes the required symbols in a single pass per module and releases the file buffers.

On the pinned twinui.pcshell.dll (file version 10.0.26100.10248), ShouldCreateComponent
(RVA 0x1ab620) reads a 149-entry table at 0x781d50. Entry 135 points to
IsGamingOverlayExperienceManagerEnabled (0x18300). This optional component was
entry 134 on 26100.8875. The filter uses its CLSID and preserves Windows' other
decisions. Both the desktop child and local fallback use the embedded policy.

Two pre.9 dumps implicated the manager's view-destruction path through
GameBarWindowControlImpl to FrameFactory::DestroyFrameWithWrapper, which
dereferenced a null wrapper at 0xf2f35. Skipping the manager avoids registering
that listener through this controller. Game Bar overlay display and window
tracking may be unavailable in Lotus. Explorer and system settings are unchanged.

When Lotus owns tiling for this sign-in, the embedded policy also omits the
Shell Snap component by CLSID before Start. Standalone hosts are unchanged.
