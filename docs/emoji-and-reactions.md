# Emoji and reactions

Mumcord has an emoji picker for your messages and lets you react to any chat message with an
emoji. Issue: #991.

## Emoji in your messages

- Click the smiley next to the message field to open the picker. Search by name (in your own
  language, English names always work), browse the categories, or pick from "Recently used".
- Type `:` and two letters (for example `:thu`) and Mumcord suggests matching emoji. A full code
  such as `:thumbs_up:` turns into its emoji as soon as you type the last colon.
- Your skin tone setting applies everywhere.
- Emoji look the same on Windows, macOS and Linux, because Mumcord draws them itself. If you copy
  a message, you get the normal emoji characters.
- People on the original Mumble client see your emoji as ordinary characters.

![Emoji picker, dark](images/screenshots/emoji-picker-dark.png)

![Emoji picker, light](images/screenshots/emoji-picker-light.png)

## Reacting to a message

You can react to any message you can see, in a channel or in a private chat: your own, other
people's, and messages that came from the history. A reaction is a small emoji under the message.

- **Add a reaction:** open the message's right-click menu and choose "Add reaction", or select the
  message and press `+`. A row with your six most-used emoji opens (until you have used six, it
  shows 👍 ❤️ 😂 😮 😢 🎉). Pick one, or choose "More" for the full picker.
- **Use an existing reaction:** click its chip under the message to add your own. Click it again to
  take your reaction back. The "+" chip next to the chips opens the picker for a new emoji.
- You can use several different emoji on one message, but each emoji counts once per person.

![The quick row with More, dark](images/screenshots/reactions-quick-row-dark.png)

![The quick row with More, light](images/screenshots/reactions-quick-row-light.png)

## What you see under a message

Each emoji is one chip with a number: how many people reacted with it. Your own reactions are
tinted. When there are more than ten different emoji, the rest hide behind a "+N" chip; click it to
show them and click "Show fewer" to fold them again.

![Reaction chips, dark](images/screenshots/reactions-chips-dark.png)

![Reaction chips, light](images/screenshots/reactions-chips-light.png)

## Who reacted

Everyone who can see a message can see who reacted to it, just like the message itself. There are
no anonymous reactions.

- Hover a chip (or move the keyboard focus onto it) to see the emoji's name and the names of the
  people who reacted. You come first, shown as "You".
- For a full list, choose "View reactions" in the message's right-click menu, or "and more" in the
  tooltip. The dialog has one tab per emoji with everyone who used it.

![Who reacted, dark](images/screenshots/reactions-tooltip-dark.png)

![Who reacted, light](images/screenshots/reactions-tooltip-light.png)

![View reactions, dark](images/screenshots/reactions-dialog-dark.png)

![View reactions, light](images/screenshots/reactions-dialog-light.png)

Names are the person's current name when they are online, otherwise the last name Mumcord saw
with their certificate. Nobody can react in somebody else's name. Reactions from people you have
blocked are not counted and their names are not shown while the block lasts.

## Private chats

Reactions work in private chats too. They only ever reach you and your chat partner. If your
partner is offline, Mumcord keeps your reaction and delivers it when they are back, for up to 30
days.

![Reactions in a private chat, dark](images/screenshots/reactions-private-dark.png)

![Reactions in a private chat, light](images/screenshots/reactions-private-light.png)

## Good to know

- **Limits:** a message takes at most 20 different emoji, and one person can use at most 10 of
  them on one message. When a limit is reached, other emoji are greyed out with a short reason.
- **No notifications:** a reaction never makes a sound, never counts as unread, never shows a
  badge and never appears in the activity log, not even on your own message.
- **Edits and deletions:** an edited message keeps its reactions. When a message is deleted, its
  reactions go with it.
- **Offline:** while you are not connected to a server, you can see the chips but not change them.
- **Mumble users:** people on the original Mumble client, and on older Mumcord versions, see
  nothing of reactions. No stray text is added to the chat.
- **Catching up:** if you were away, you get the reactions of channel messages when Mumcord syncs
  the history, from the person who reacted, from anyone who saw it, or from the history bot. If a
  reaction comes from someone other than the person who made it, the tooltip says whose history it
  is from. It is replaced as soon as the person's own client confirms it, and it never replaces
  what you saw yourself.
- **Clearing history:** "Clear history" and automatic deletion remove the reactions of the
  messages they remove. Reactions that were taken back are forgotten after 90 days.

How the engine and other programs handle reactions is described in
[engine-api.md](engine-api.md) and [history-sync.md](history-sync.md).
