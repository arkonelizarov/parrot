# Security in Parrot

The short version, for Parrot on a Mac. All the rules: [SECURITY-STANDARD.md](SECURITY-STANDARD.md).

## Common to all Superdone apps

- No analytics, no ads, no crash reports sent anywhere.
- The app asks GitHub for its latest release and downloads it from there. With Auto-update off it still asks, so that it can offer the new version, but downloads nothing until you click Update.
- An update is installed only if it is signed by the same developer, notarized by Apple and newer than the installed version. The check is repeated right before the app is replaced.
- Passwords, keys and what you type or dictate are never written to the log.
- Every release is reviewed for security before it is published.
- To report a vulnerability privately, see [SECURITY.md](../SECURITY.md).

## 1. What we protect

- 1.1. Your voice, recordings and dictated texts.
- 1.2. Your key for the AI service.

## 2. How it is protected

- 2.1. Your voice never leaves your Mac. Speech is recognized right on it.
- 2.2. Recording starts only when you start it, and you can see it.
- 2.3. Ordinary dictation is not sent anywhere.
- 2.4. The AI gets only the text you dictated with an AI shortcut. It does not get the sound, the history or the screen.
- 2.5. The answer of the AI is cleaned before it is pasted, and does not run anything by itself.
- 2.6. A speech model that Parrot downloads is checked before Parrot opens it.
- 2.7. Parrot does not record what you type.

## 3. What is stored

- 3.1. Texts and recordings, only on your Mac. You can limit how long they are kept, and delete them all at once.
- 3.2. What you delete is removed from both the folder and the database, not just hidden.
- 3.3. The AI key, in the Keychain, the protected storage of macOS.

## 4. Permissions

- 4.1. Microphone: to hear you.
- 4.2. Accessibility: to type the text for you.

## 5. Network connections

- 5.1. A storage of speech models, for the model.
- 5.2. The AI service you chose, only when you use it.

## 6. What this does not protect from

- 6.1. The AI service sees the text you send it.
- 6.2. If Copy last text is on, your last text stays on the clipboard, where other programs can read it.
