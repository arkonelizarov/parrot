# handy-keys in Parrot

This is handy-keys 0.3.5 from crates.io (MIT, see LICENSE) without its examples
and integration tests, changed on macOS only:

- The event tap is taken down on every change of the Accessibility permissions,
  and put back only while Parrot has its own. The original always switched a
  disabled tap on again. With the permission gone, that blocked every click and
  key on the Mac until the process ended or the Mac was restarted.
- Mouse buttons are watched through a listen-only tap, which the system never
  waits for. A mouse-button shortcut therefore also reaches the focused app.

The changes are in `src/platform/macos/listener.rs` and `trust_watch.rs`. Drop
this copy once a released handy-keys does the same.
