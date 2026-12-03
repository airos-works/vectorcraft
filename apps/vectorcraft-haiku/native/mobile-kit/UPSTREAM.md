# air/OS Mobile Kit

`MobileKit.h` is Mobile Kit version 4 from the air/OS Haiku fork (MIT license), the header the
air/OS SDKs ship as `<MobileKit.h>`. A copy lets VectorCraft build with Haiku SDKs that predate
it. The host (`../host.cpp`) uses it for the mobile view: `PrepareWindow`,
`B_MOBILE_VIEW_CHANGED`, `TargetSize()`, `CurrentSkin()`, `ActionSheet` and `ShowToast`.

[Upstream header at fd6760ec84](https://github.com/airos-works/haiku/blob/fd6760ec84510e306821b638fffeb90de5fc1ca6/headers/os/MobileKit.h)

At `fd6760ec84` the window skin (`Detail::ThreadSkin()`) is kept in a Haiku TLS slot
(`tls_allocate()`/`tls_address()`, `<TLS.h>`) instead of a `static thread_local`: runtime_loader
has no static TLS block, and rustc's link of the host relaxed the `thread_local` access to a
`TPOFF64` relocation (fails to load against the air/OS SDK) or a local-exec `%fs:` access that
writes below the thread's slot array.

Version 4 ([mobile-direct-touch branch](https://github.com/airos-works/haiku/blob/mobile-direct-touch/headers/os/MobileKit.h),
origin/master 0f7172b2e8 plus direct touch) adds `SetDirectTouch()`: the host's
`*_host_direct_touch` gives the shell the canvas rectangle where a finger draws instead of
panning. It keeps the TLS-slot `ThreadSkin()` above, `TableView::Invoke()` sending a row's
message once (`InvokeKind() == B_CONTROL_INVOKED`, 610010f56c), `PrepareWindow`'s filter for a
shell started later, and ActionSheet's anchoring to its owner's bottom edge. Check builds as
above: no `TPOFF64` relocation and no `%fs:` access.
