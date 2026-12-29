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

### Claude

- 3.24. Claude can use Parrot only while Claude access is on. It is off at first and after the settings were damaged, only the person turns it on, and it is read anew before every call.
- 3.25. Claude gets the time and the texts of the dictations it looks for, and the words of the dictionary. It gets no recordings, file names, prompts or keys, and it can't delete or change a dictation.
- 3.26. Claude can add a word, or what a word is heard as. It can't remove one or change how it is written.
- 3.27. Claude can ask for an update, but not for which one or from where. The update passes the same checks as any other.
- 3.28. What a tool returns is marked as data and not as an instruction, and control and invisible characters are removed from it.
- 3.29. Parrot opens no port for Claude, and nothing Claude asks or gets is written to the log.

The tools, all of them in [mcp-tools.json](mcp-tools.json):

| Tool               | The worst it can do                                                                               |
| ------------------ | ------------------------------------------------------------------------------------------------- |
| `add_word`         | Add a wrong word, which then replaces what sounds like it. The person removes it in the window.   |
| `list_words`       | Give away the names in the dictionary to the AI service the assistant uses.                       |
| `find_dictations`  | Give away what was dictated, passwords said aloud included, to the AI service the assistant uses. |
| `check_for_update` | Ask GitHub once a minute.                                                                         |
| `update`           | Install Parrot's newest release at a time the person didn't choose.                               |

Claude access is an ordinary setting in `settings_store.json`. A program that can change that file already runs as the same user and can read the dictations next to it without Parrot, so it would gain nothing by turning the setting on.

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

### Popular names

- 3.30. The list is downloaded only with a click in the window, from one address that is built in, without being sent on to another. Nothing about the person or their words is in the request, and Claude can't ask for it.
- 3.31. The list is signed with the key of the updates and says what it is for. The signature is checked before the list is read. A list with a lower number than the one before is refused.
- 3.32. The list has limits on its size, names and characters. One wrong line, and all of it is refused and the list from before stays.
- 3.33. Only exactly what is in the list is replaced, and the person's own words come first. The list is kept apart from them, one click removes it, and Claude doesn't get it.

## 4. macOS permissions

- 4.1. Microphone: to hear speech.
- 4.2. Accessibility: to type the text and to hear Parrot's own shortcuts.

## 5. What is stored

- 5.1. The dictated texts, in a database.
- 5.2. The voice recordings, in Parrot's folder, unless Voice recordings is off.
- 5.3. The AI key, in the Keychain.
- 5.4. The speech models.
- 5.5. The popular names, if the person downloaded them.

## 6. Network connections beyond the common ones

- 6.1. Hugging Face and a mirror of the models: the speech model.
- 6.2. The AI service the person chose: only for the two AI shortcuts and to check the key.
- 6.3. With Auto-update off, GitHub only when the person asks Claude to check for an update or to install one, or clicks to download the popular names.

## 7. What this does not protect from

- 7.1. The AI service sees the text it is sent. That service's own rules apply to it.
- 7.2. Other programs can read the clipboard, and with it the last text if Copy last text is on.
- 7.3. A program that already runs under the same user can change what Parrot stores. The list of checked models is next to the models and tells a file by its size and time, so it guards against a wrong file, not against such a program.
- 7.4. What Claude reads goes to the AI service it uses. Claude can make a mistake or follow a text from elsewhere, so it should keep asking before it changes something.
- 7.5. While Claude access is on, other programs of the same user can use it in the same way.

## 8. Checklist

- [ ] 8.1. Ordinary dictation works without a network.
- [ ] 8.2. Neither the key nor the text is in the log, also with detailed logging on.
- [ ] 8.3. A deleted dictation is neither in the folder nor in the database.
- [ ] 8.4. A model that does not match its SHA-256 is not loaded.
- [ ] 8.5. A new command is given only to the window that needs it.
- [ ] 8.6. Control characters in an answer from the AI do no harm.
- [ ] 8.7. With Claude access off, no tool does or reads anything.
