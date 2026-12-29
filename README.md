<div align="center">

<img src="docs/icon.png" width="128" alt="Parrot icon">

# Parrot

**Say it messy. Claude gets it clean. Dictation for the Mac, in Russian and English.**

Parrot is a free, open-source dictation app for the Mac. Press a shortcut, talk, and the text appears where your cursor is. Speech is recognized on the Mac itself.

### [Download for Mac](https://github.com/arkonelizarov/parrot/releases/latest/download/Parrot.dmg)

<img src="docs/screenshot.png" width="460" alt="The Parrot window: three shortcuts for dictation, an instruction for AI and a translation to English, and a few settings below">

</div>

## What it does

- **Dictate.** Types what you said. Mix Russian and English as you like, there is nothing to switch.
- **Instruction for AI.** Turns loose speech into a clear task: no filler, nothing lost. It also tells the AI if you are unhappy with the last result.
- **Translate to English.** Say it in Russian, get well-structured, natural English.

You see your words while you speak, and the last text stays on the clipboard. If the AI doesn't answer, Parrot pastes what you said and tells you why.

**Dictionary** is for the names that dictation gets wrong: a colleague, a product, a service at work. Add one the way it's written, and Parrot writes it like that from the next dictation, even if it heard it in Russian letters. If it still gets one wrong, right-click the word in History and type the right one. A common word that sounds the same is replaced too.

For well-known names such as GitHub, Slack and iPhone, click **Download** next to **Popular names** there. Parrot then gets [a list](popular/names.json) from GitHub, only with that click and without telling anything about you or your words. Only exactly what is in the list is replaced, your own words come first, and one click removes it.

**Claude access** lets Claude on your Mac find what you said yesterday and add a word to your dictionary. It is off until you turn it on.

**History** keeps your texts and recordings on your Mac, so you can play or copy them. Right-click one to delete it, or switch **Voice recordings** off to keep only the texts. Then, if the recognition fails, there is no recording to go back to. The last three texts are also in the menu bar.

## Private by design

Your voice never leaves your Mac: speech is recognized on it, even offline. The two AI shortcuts send only the recognized text, to the AI service you choose, with your own API key. If you turn on Claude access, Claude can also read your dictated texts. The key is kept in the macOS Keychain. Every release passes its tests and a separate security review before it reaches you.

## Get started

1. [Download Parrot](https://github.com/arkonelizarov/parrot/releases/latest/download/Parrot.dmg), open it and drag Parrot to Applications. Then open Parrot there.
2. Allow the microphone, so Parrot can hear you, and Accessibility, so it can type into other apps. Let it download its speech model, about 250 MB.
3. Press <kbd>⌥</kbd> <kbd>Space</kbd> and talk. Press it again to stop.
4. For the two AI shortcuts, paste an API key from Anthropic, OpenAI, OpenRouter, Groq or Cerebras.

You can change every shortcut, and the prompt behind each AI one. Parrot needs a Mac with Apple silicon and macOS 14 or later.

## Use with Claude

Claude Code can find what you dictated, read your dictionary and add words to it, and update Parrot.

1. In Parrot, turn on **Claude access**, the robot at the bottom of the window.
2. [Connect Claude](https://superdone.co/parrot#claude) with one command in Terminal:

   ```bash
   claude mcp add --scope user parrot -- /Applications/Parrot.app/Contents/MacOS/Parrot --mcp
   ```

3. Start a new session and ask, for example:
   - “What did I dictate yesterday about the release?”
   - “Add Siobhan to my dictation dictionary, it hears her as Shivon.”
   - “Is there an update for Parrot? Install it.”

What Claude reads goes to the AI service it uses. It gets the time and the text of the dictations it looks for and the words in your dictionary, but no recordings, and it can't delete anything. Claude can make a mistake or follow a text on some web page, so let it keep asking you before it changes the dictionary or updates Parrot. While Claude access is on, other programs on your Mac can use it in the same way; turn it off when you don't need it.

## Update

Parrot updates itself. It looks for a new version every hour and installs it while you aren't dictating and nobody has touched its window for five minutes. To get it right away, switch **Auto-update** off and on again. While it is off, Parrot contacts GitHub only if you ask Claude to update it or download the popular names. Your settings, history and permissions stay.

Up to 0.3.1, macOS knew Parrot by its first name, Say. After the update to 0.4.0 it asks you to allow Microphone and Accessibility once more, and may ask for your Mac's password to hand over the AI key. If Login Items in System Settings still lists Say, remove it there.

If you have 0.3.0 or older, Parrot can't update by itself. Download it once more, or run this in Terminal:

```bash
curl -fsSL https://raw.githubusercontent.com/arkonelizarov/parrot/main/scripts/update.sh | bash
```

## Remove

Choose **Remove key** in Parrot if you added one, switch **Auto-launch** off, quit Parrot and move it to the Trash. If you connected Claude, run `claude mcp remove --scope user parrot`. To remove what it kept as well, delete these folders:

- `~/Library/Application Support/co.superdone.parrot`: your settings, texts and recordings
- `~/.cache/huggingface/hub/models--handy-computer--…`: the speech models
- `co.superdone.parrot` in `~/Library/Logs`, `~/Library/Caches` and `~/Library/WebKit`

If you back up with Time Machine, your settings, texts and recordings are in the backup too, and so is the AI key, which only your Mac password opens. Delete them there as well if you want them gone.

## The shortcuts stopped working

While you type a password, macOS hides the keyboard from every other app. It calls this Secure Input. Sometimes an app leaves it on, and then Parrot can't see its shortcuts. Parrot names the app if macOS tells it.

1. Click out of any password field, or finish typing the password.
2. In Terminal, open the **Terminal** menu and switch **Secure Keyboard Entry** off. iTerm has the same item in its **iTerm2** menu.
3. Quit the app that Parrot names, and open it again.
4. If that doesn't help, lock the Mac, unlock it with your password, or restart it.

## Questions

**Is it only for Claude?** No. The text appears wherever your cursor is: in ChatGPT, in an email, in a chat.

**Does it work offline?** Dictation does, once the speech model is downloaded. The two AI shortcuts need the internet.

**Which languages does it understand?** Russian and English, mixed as you like.

**What does it cost?** Parrot is free. The two AI shortcuts use your own API key, and that AI service may charge you.

**Will it run on my Mac?** Yes, if it has Apple silicon and macOS 14 or later.

---

<sub>Based on [Handy](https://github.com/cjpais/Handy) by CJ Pais · [Security](docs/SECURITY-STANDARD-SUMMARY.md) · [For developers](docs/DEVELOPMENT.md) · [MIT License](LICENSE) · Parrot is not affiliated with or endorsed by Handy.</sub>
