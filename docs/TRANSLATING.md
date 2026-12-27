# Add or correct a language

Everything Hitchhound says stands in one text file per language: `crates/face/lang/en.txt` is the original, all others are
translations of it. You need a text editor and your language. You do not need to know how to program.

| File | Language | State |
|---|---|---|
| `en.txt` | English | the original |
| `zh-CN.txt` | Simplified Chinese | written together with the original |
| `zh-TW.txt` | Traditional Chinese | machine translated, not yet checked by a native speaker |
| `ja.txt` | Japanese | machine translated, not yet checked by a native speaker |
| `ko.txt` | Korean | machine translated, not yet checked by a native speaker |
| `es.txt` | Spanish | machine translated, not yet checked by a native speaker |
| `de.txt` | German | machine translated, not yet checked by a native speaker |
| `fr.txt` | French | machine translated, not yet checked by a native speaker |
| `pt-BR.txt` | Brazilian Portuguese | machine translated, not yet checked by a native speaker |
| `ru.txt` | Russian | machine translated, not yet checked by a native speaker |

## Correct a sentence

Open the file, change what stands to the right of the `=`, and send it as a pull request. If you do not use pull requests,
open an issue with the old sentence and the better one. One sentence is enough, nobody has to go through the whole file.

If you have read a whole file and it is good now, change its first line to "checked by" and your name (or no name, as you
like) and the line in the table above.

## Add a language in five steps

1. **Copy `en.txt`** and name the copy after your language, the way Windows writes it: `it.txt` for Italian, `tr.txt` for
   Turkish, `pt-PT.txt` for European Portuguese. Save it as UTF-8 (Notepad does that by itself).
2. **Say in the first line how it was made**: by you, or by a machine and not yet checked. Then fill in the block "About the
   language": what the language calls itself, how it counts, and whether it writes 1.5 or 1,5. The notes in the file explain
   each line.
3. **Translate the right side of every line.** Leave the part before the `=` alone. The lines that begin with `#` tell you
   where a text appears and what the words in braces stand for.
4. **Leave out what stays the same.** A line that is missing appears in English, so names such as OneDrive need no line, and
   a half-finished file already works.
5. **Send the file** as a pull request, or attach it to an issue. We try it and tell you if something does not fit.

Nothing else is needed. The file puts itself into the menu, and Windows in your language picks it by itself.

## What to look out for

- **Words in braces** such as `{program}` or `{time}` are filled in by the program. Keep all of them, and put them where your
  language wants them.
- **Names never change their form.** `{culprit}` can be "Chrome", "the disk" or a program nobody has heard of. If your language
  bends names or needs to know their gender, build the sentence so that it does not matter. The Russian file puts them in
  brackets, the German one always makes them the subject.
- **"Not sure" stays "not sure".** Hitchhound names a program only when there is proof. Texts with "probably", "it looks like"
  or "we could not tell" must sound just as careful in your language, and the others must not sound more certain than the
  English ones. This is the most important rule.
- **Nobody is accused.** "It kept the disk busy" is a fact, "it ruined your day" is not. Say what happened, without blame and
  without jokes about the program.
- **Write for people who are not interested in computers.** They know "disk" and "memory". They do not know "thread", "lock"
  or "driver stack".
- **Speak to the reader politely**, the way Windows does in your language.
- **Keep it short** where the notes say so. Buttons, the menu and the words below the bars have little room.
- **Menu paths** such as Settings > Apps must be the words that Windows itself uses in your language.
- **Links**: a line that ends in `.url` may point to the same help page in your language. It must stay on the same website as
  the English one. If you have no such page, leave the line out and write "(English)" behind the link's text.

Languages that are written from right to left, such as Arabic and Hebrew, do not work properly yet: the page and the note
would need changes first. Please open an issue before you put work into one.

## If you want to try it yourself

This needs [Rust](https://rustup.rs). In the folder of the project:

```
cargo test --release -p lagcam-face
```

It says which line has a mistake: a forgotten `{word}`, a text that is too long, a link to another website, a "probably"
that reads the same as the certain text. A line with a wrong `{word}` or link is left out and appears in English; it cannot
stop the program.

To read every sentence the program can form in your language, here Italian:

```
set SHOW=it
cargo test --release -p lagcam-face every_combination_reads -- --nocapture
```

(On Linux write `SHOW=it` in front of the second line instead.)
