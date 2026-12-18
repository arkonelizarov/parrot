<div align="center">

<img src="docs/icon.png" width="128" alt="Parrot icon">

# Parrot

**The dictation app that lets you swear at Claude without limits. For the Mac, in Russian and English.**

Press a shortcut, talk, and the text appears where your cursor is.

### [Download for Mac](https://github.com/arkonelizarov/parrot/releases/latest/download/Parrot.zip)

<img src="docs/screenshot.png" width="460" alt="The Parrot window: three shortcuts for dictation, an instruction for AI and a translation to English, and a few settings below">

</div>

## What it does

- **Dictate.** Types what you said. Mix Russian and English as you like, there is nothing to switch.
- **Instruction for AI.** Turns loose speech into a clear task: no filler, no swearing, nothing lost. It also tells the AI how irritated you are.
- **Translate to English.** Say it in Russian, get well-structured, natural English.

You see your words while you speak, and the last text stays on the clipboard. If the AI doesn't answer, Parrot pastes what you said and tells you why.

**History** keeps your texts and recordings on your Mac, so you can play, copy or delete them. The last three texts are also in the menu bar.

## Private by design

Your voice never leaves your Mac: speech is recognized on it, even offline. The two AI shortcuts send only the recognized text, to the AI service you choose, with your own API key. The key is kept in the macOS Keychain.

## Get started

1. [Download Parrot](https://github.com/arkonelizarov/parrot/releases/latest/download/Parrot.zip), move it to Applications and open it.
2. Allow the microphone and Accessibility, and let Parrot download its speech model, about 250 MB.
3. Press <kbd>⌥</kbd> <kbd>Space</kbd> and talk. Press it again to stop.
4. For the two AI shortcuts, paste an API key from Anthropic, OpenAI, OpenRouter, Groq or Cerebras.

You can change every shortcut, and the prompt behind each AI one. Parrot needs a Mac with Apple silicon.

## Update

Parrot updates itself. It looks for a new version every hour and installs it while you aren't dictating and its window is closed. To get it right away, click **Update** at the bottom of the window or in the menu bar. You can also switch **Auto-update** off and only get the button. Your settings, history and permissions stay.

If you have 0.1.5 or older, download Parrot once more, or run this in Terminal:

```bash
curl -fsSL https://raw.githubusercontent.com/arkonelizarov/parrot/main/scripts/update.sh | bash
```

---

<sub>Based on [Handy](https://github.com/cjpais/Handy) by CJ Pais · [For developers](docs/DEVELOPMENT.md) · [MIT License](LICENSE) · Parrot is not affiliated with or endorsed by Handy.</sub>
