# JIMAO Android game thread patch

This directory is the `android-activity` 0.6.0 source package published on crates.io. Its upstream archive SHA-256 is `ef6978589202a00cd7e118380c448a08b6ed394c3a8df3a430d0898e3a42d046`. The original licenses and upstream source revision are included.

The GameActivity glue gives its existing native game thread a 16 MiB stack. JIMAO's initialization can exceed the default Android pthread stack. Keeping the existing thread preserves Winit's native event loop and window ownership. Thread creation errors are logged immediately. The build script watches the patched glue file at its actual source path.
