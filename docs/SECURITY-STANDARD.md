# Parrot security standard

The rules Parrot is built and reviewed by, on a Mac. Short version: [SECURITY-STANDARD-SUMMARY.md](SECURITY-STANDARD-SUMMARY.md).

## Common to all Superdone apps

- No analytics, no ads, no crash reports sent anywhere.
- The app asks GitHub for its latest release and downloads it from there. You can turn this off with Auto-update.
- An update is installed only if it is signed by the same developer, notarized by Apple and newer than the installed version. The check is repeated right before the app is replaced.
- Passwords, keys and what you type or dictate are never written to the log.
- Every release is reviewed for security before it is published.
- To report a vulnerability privately, see [SECURITY.md](../SECURITY.md).

## 1. What we protect

- 1.1. The voice, the recordings and the recognized text.
- 1.2. The key of the AI service.
- 1.3. The Microphone and Accessibility permissions: nobody else may make use of them.

## 2. Who we protect it from

- 2.1. Someone else's script in Parrot's window.
- 2.2. A speech model that was swapped.
- 2.3. A harmful answer from the AI.
- 2.4. Another program on the Mac.

## 3. Rules

### Voice

- 3.1. The sound never leaves the Mac. Speech is recognized on it.
- 3.2. Recording starts only when the person starts it, and it is always visible.
- 3.3. The microphone is released after a recording.

### History

- 3.4. The person sees how much is stored, can limit how many recordings are kept or for how long, can turn off keeping recordings, and can delete them all.
- 3.5. What is deleted is gone from the folder and from the database, its free SQLite pages included. If deleting fails, the person is told.
- 3.6. The name of a recording is accepted only as a plain file name, without a path.

### AI key

- 3.7. The key is saved only in the Keychain.
- 3.8. The old key is not deleted until the new one is saved, or the person is told.
- 3.9. Plain http is allowed only to this same Mac.

### AI

- 3.10. The AI is called only by its own two shortcuts. Ordinary dictation does not use the internet.
- 3.11. Only the recognized text and the instructions are sent. The sound, the history, the screen and the clipboard are not.
- 3.12. The dictated text is kept apart from the instructions, so that the AI rewrites it and does not carry it out.
- 3.13. Control characters are removed from the answer. Return is not pressed unless the person has turned that on.
- 3.14. A failure of the AI does not lose the dictation.

### Typing into other apps

- 3.15. Accessibility is used only to paste the text and for Parrot's own shortcuts.
- 3.16. Keystrokes are not recorded.
- 3.17. While the text is being pasted, it is marked on the clipboard as hidden, so that clipboard managers skip it. After that it stays there as an ordinary copy if Copy last text is on, as it is at first. If it is off, the text or picture that was there before is put back.

### Models

- 3.18. A model from the catalog is checked against the SHA-256 in the app before it is first used, also when the file was already on the disk: in the models folder or in the shared Hugging Face cache. A file that has changed is checked again.
- 3.19. A download that was not checked does not count as ready, not even after a crash.

### Windows

- 3.20. The CSP is strict, and no outside pages or scripts are loaded.
- 3.21. Each window may call only the Parrot commands that its own code calls.
- 3.22. The only files a window can read are in the recordings folder.

### Signature of an update

- 3.23. On top of the common checks, the archive of an update is signed with a Tauri key. The private half is only in the Keychain.

## 4. macOS permissions

- 4.1. Microphone: to hear speech.
- 4.2. Accessibility: to type the text and to hear Parrot's own shortcuts.

## 5. What is stored

- 5.1. The dictated texts, in a database.
- 5.2. The voice recordings, in Parrot's folder, unless Voice recordings is off.
- 5.3. The AI key, in the Keychain.
- 5.4. The speech models.

## 6. Network connections beyond the common ones

- 6.1. Hugging Face and a mirror of the models: the speech model.
- 6.2. The AI service the person chose: only for the two AI shortcuts and to check the key.

## 7. What this does not protect from

- 7.1. The AI service sees the text it is sent. That service's own rules apply to it.
- 7.2. Other programs can read the clipboard, and with it the last text if Copy last text is on.
- 7.3. A program that already runs under the same user can change what Parrot stores. The list of checked models is next to the models and tells a file by its size and time, so it guards against a wrong file, not against such a program.

## 8. Checklist

- [ ] 8.1. Ordinary dictation works without a network.
- [ ] 8.2. Neither the key nor the text is in the log, also with detailed logging on.
- [ ] 8.3. A deleted dictation is neither in the folder nor in the database.
- [ ] 8.4. A model that does not match its SHA-256 is not loaded.
- [ ] 8.5. A new command is given only to the window that needs it.
- [ ] 8.6. Control characters in an answer from the AI do no harm.
