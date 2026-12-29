# Popular names

Names that Parrot writes right after a click on **Download** in Dictionary. Each has what it is heard as, and only exactly that is replaced.

- `names.json` is the list. To change it, raise `number`: Parrot refuses a list with a lower one than it had before.
- `names.signed` is the same list with the signature of Parrot's key in its first line. It is what Parrot downloads, from the `main` branch. Make it with `scripts/sign-names.sh`.
- `tests/` has common words of Russian and English. None of them may be in the list, or ordinary speech would change, so names such as Docker (a docker), Zoom and Android are left out. You can add those to your own dictionary.

Up to 1000 names, 10 things heard for each, 40 characters, 256 KB. Latin and Russian letters, numbers and `. - + & ' /`. The checks and the tests are in `src-tauri/src/popular_names.rs`.

The common words are by [Hermit Dave](https://github.com/hermitdave/FrequencyWords), under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). They are used only by the tests and aren't part of the app.
