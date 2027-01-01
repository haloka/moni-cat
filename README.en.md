# Moni (`moni-cat`)

[中文](README.md) | **English** | [日本語](README.ja.md)

A tiny neon-rimmed black desktop cat built just for fun.

Coding gets quiet sometimes, so I wanted a little companion to hang out by the cursor without getting in the way—chasing your pointer, batting at clicks, rolling over for belly rubs, sneaking in the occasional booty scoot, politely fading out while you type, and even panting when your PC runs hot.

- **Controls**: Stays put by default: drag it, click it, or right-click for the menu. Turn on following in the menu to have it chase your cursor; clicks then pass right through, so hold `Ctrl` to drag or open the menu. Supports Chinese, English, and Japanese—switchable anytime in the menu.
- **Characters**: Cat, frog, Benjamin the rabbit or Test Frog. Switch under "Character" in the menu, or start with `--skin frog`, `--skin rabbit` or `--skin plush`.
- **Tricks**: Waving, dancing, snacking, sipping tea, reading, listening to music, blowing bubble gum and floating on a balloon. They happen on their own when the mouse rests, or pick "Show a Trick" in the menu for the next one. A character can also have acts of its own: Test Frog runs a test plan, hunts bugs and sits through meetings.
- **Remembers your choices**: character, size, speed, language and the other menu settings are kept for next time.
- **Word cards**: pick "Draw a Word Card" in the menu, or let one pop up every five minutes to an hour: "Learn New Words" brings words you haven't seen, "Review Word Book" brings back the ones you saved. You can use both, and the card's title says whether a word is new or a review. Japanese N3 to N1 and four levels of English, each card with a word, its reading and an example sentence to read aloud one to three times or on repeat; swipe left to skip or right to save. The text can be copied, and links open the word in online dictionaries. Your word book stays on your own computer; sources and licences are in [cards/README.md](cards/README.md).
- **Updates**: checks GitHub for a new release at launch and once a day, and tells you next to your pet. Download opens the release page. The same version is mentioned at most once every seven days, and nothing is downloaded or installed by itself. Use Check for Updates in the menu to check any time.
- **More with word cards**: select text on a card or in an AI answer then use the button that appears or right-click to save it, or press Play to hear just that part. In the word book, Auto Play at the top right reads each card and moves on to the next. English words use a human recording when there is one: playing a word looks it up on Wiktionary, and recordings come from Wikimedia Commons volunteers (Creative Commons; see each file's page for author and terms).
- **Explain with AI**: connect your own Google Gemini or OpenAI key in "AI Settings" to get an explanation under the card and ask follow-up questions, in one of five styles (exam prep, story, conversation, pronunciation, in the news) or your own. In the News searches for articles from the past month that use the word and lists its sources; it needs a key with billing turned on. The system stores your key encrypted (macOS Keychain or Windows Credential Manager), and nothing is sent until you ask.
- **Zoo**: copy the room code from your group chat and pick "Join a room" in the menu to meet your colleagues' pets and battle them. Windows and Mac can share a room. Rooms start peaceful; nobody can be hurt unless both sides choose to fight, and everything fades away while you type. How it works: [docs/zoo](docs/zoo/README.md) (Chinese).
- **Platforms**: Windows & macOS (Apple Silicon).

> Just a personal hobby toy. Source code is licensed under MIT / Apache-2.0; cat artwork is for personal use only.
