# Translation glossary

Rules for every language under `ui/src/locales/<language>/`. They keep the translations consistent with English and with each other. Anyone changing a translation follows them; a reviewer who disagrees with a rule changes it here first, then applies it everywhere.

## Register and tone

- Speak to the user informally, as English does ("you", not "one" or a formal pronoun): German "du", French "tu", Spanish "tú", Italian "tu", Dutch "je", Polish "ty", Hungarian "te", Turkish "sen", and the informal form in every other language. Use it in every file of the language, never mixed. Hindi is the exception: its apps address the user with the polite "आप" (see its section).
- Speak to the user informally, as English does ("you", not "one" or a formal pronoun): German "du", French "tu", Spanish "tú", Italian "tu", Dutch "je", Polish "ty", Hungarian "te", Ukrainian "ти", and the informal form in every other language. Use it in every file of the language, never mixed. Hindi is the exception: its apps address the user with the polite "आप" (see its section).
- Speak to the user informally, as English does ("you", not "one" or a formal pronoun): German "du", French "tu", Spanish "tú", Italian "tu", Dutch "je", Polish "ty", Hungarian "te", and the informal form in every other language. Use it in every file of the language, never mixed. Norwegian Bokmål uses "du" as well. Hindi is the exception: its apps address the user with the polite "आप" (see its section).
- Speak to the user informally, as English does ("you", not "one" or a formal pronoun): German "du", French "tu", Spanish "tú", Italian "tu", Dutch "je", Polish "ty", Hungarian "te", and the informal form in every other language. Use it in every file of the language, never mixed. Hindi and Japanese are the exceptions: Hindi apps address the user with the polite "आप", Japanese software uses polite です/ます sentences (see their sections).
- Speak to the user informally, as English does ("you", not "one" or a formal pronoun): German "du", French "tu", Spanish "tú", Italian "tu", Dutch "je", Polish "ty", Hungarian "te", and the informal form in every other language. Use it in every file of the language, never mixed. Hindi and Korean are the exceptions: their apps address the user politely (Hindi "आप", Korean 합니다/하세요; see their sections).
- Short and plain, like the English text. Buttons, tabs, menu entries and badges use the shortest natural wording; a button is a verb ("Join", "Save"), not a sentence.
- Use the words that the language's own large apps use for the same thing (the localisations of Windows, Android, Firefox, Discord). No words from a neighbouring language.
- Keep capitalisation rules of the language (e.g. sentence case in French and Spanish titles, nouns capitalised in German).

## Words that stay in English

These are names or established technical terms. They are never translated, transliterated or declined into a different spelling. Where the grammar of a language needs an ending (Finnish, Hungarian, Irish, Maltese …), attach it the way the language does for foreign names (e.g. "Mumcordiin", "Mumcordot", "Mumcord-ilta").

| Term                                                     | Note                                                                                                                                                                                                          |
| -------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Mumcord                                                  | Product name.                                                                                                                                                                                                 |
| Mumble                                                   | Protocol and the other client; also in "Mumble server".                                                                                                                                                       |
| mumpeer, mumbot                                          | Companion service names, lower case.                                                                                                                                                                          |
| YouTube, Spotify, Twitch, GitHub, Discord, TeamSpeak     | Service names.                                                                                                                                                                                                |
| Push-to-talk                                             | Keep the English term, with the hyphens. A language may decline or compound it, and capitalise it by its own rules (German "Push-to-Talk-Taste"), but not translate it. The abbreviation "PTT" stays as well. |
| Opus, TLS, QUIC, P2P, SHA-256, RNNoise, VAD, Mumble Link | Technical names.                                                                                                                                                                                              |
| GIF, URL, ID, IP, OK                                     | Abbreviations, unless the language has its own established abbreviation (e.g. French "URL" stays; Greek may write "ID").                                                                                      |
| Beta                                                     | The feature badge, unless the language writes it in its own script (Greek "Beta"/"Βήτα", Bulgarian "Бета").                                                                                                   |
| `{{placeholders}}` and `<0>…</0>` tags                   | Copied exactly; only their position in the sentence may move.                                                                                                                                                 |

## Words that are translated

Everything not listed above is translated, including the product words that the first machine pass sometimes left in English: player, playlist, settings, watch party, stage, overlay, whisper, badge, avatar, plugin, codec, ping, live.

- Use the word the language really uses. When the English loanword is the normal word in that language (e.g. "Plugin" in German, "avatar" in many languages, "ping" in gaming), the loanword _is_ the translation: write it in that language's spelling and grammar.
- "Live" (the badge on a screen share or camera) is translated like any other word ("En direct", "En directo", "In diretta", "Na żywo" …). Only languages that use the English word on their own broadcast badges keep "Live" (e.g. German, Dutch, Swedish, Danish).
- One English term gets one translation in the whole language. The term table of each language below lists the choices; follow it, and update it when a term changes.

## Plural forms

Plural keys end in `_one`, `_two`, `_few`, `_many`, `_other` (and `_zero` where the language has it), as the language's CLDR plural rules require. Each form must be grammatical for the numbers it covers: write `{{count}}` in every form, never a fixed "1", because `_one` also covers 21, 31 … in several languages. Chinese (zh) and Klingon (tlh) have only the `_other` form. In Hindi (hi) `_one` also covers 0. Turkish (tr) has `_one` and `_other` like English, although a Turkish noun stays singular after a number.
Plural keys end in `_one`, `_two`, `_few`, `_many`, `_other` (and `_zero` where the language has it), as the language's CLDR plural rules require. Each form must be grammatical for the numbers it covers: write `{{count}}` in every form, never a fixed "1", because `_one` also covers 21, 31 … in several languages. Chinese (zh) and Klingon (tlh) have only the `_other` form. In Hindi (hi) `_one` also covers 0. Ukrainian (uk) has `_one`, `_few`, `_many` and `_other`; whole numbers never use `_other`, but it must still be there.
Plural keys end in `_one`, `_two`, `_few`, `_many`, `_other` (and `_zero` where the language has it), as the language's CLDR plural rules require. Each form must be grammatical for the numbers it covers: write `{{count}}` in every form, never a fixed "1", because `_one` also covers 21, 31 … in several languages. Chinese (zh) and Klingon (tlh) have only the `_other` form. In Hindi (hi) `_one` also covers 0; in Icelandic (is) it covers 1, 21, 31 … but not 11.
Plural keys end in `_one`, `_two`, `_few`, `_many`, `_other` (and `_zero` where the language has it), as the language's CLDR plural rules require. Each form must be grammatical for the numbers it covers: write `{{count}}` in every form, never a fixed "1", because `_one` also covers 21, 31 … in several languages. Chinese (zh), Japanese (ja) and Klingon (tlh) have only the `_other` form. In Hindi (hi) `_one` also covers 0.
Plural keys end in `_one`, `_two`, `_few`, `_many`, `_other` (and `_zero` where the language has it), as the language's CLDR plural rules require. Each form must be grammatical for the numbers it covers: write `{{count}}` in every form, never a fixed "1", because `_one` also covers 21, 31 … in several languages. Chinese (zh), Korean (ko) and Klingon (tlh) have only the `_other` form. In Hindi (hi) `_one` also covers 0.
Plural keys end in `_one`, `_two`, `_few`, `_many`, `_other` (and `_zero` where the language has it), as the language's CLDR plural rules require. Each form must be grammatical for the numbers it covers: write `{{count}}` in every form, never a fixed "1", because `_one` also covers 21, 31 … in several languages. Chinese (zh, zh-TW) and Klingon (tlh) have only the `_other` form. In Hindi (hi) `_one` also covers 0.
Plural keys end in `_one`, `_two`, `_few`, `_many`, `_other` (and `_zero` where the language has it), as the language's CLDR plural rules require. Each form must be grammatical for the numbers it covers: write `{{count}}` in every form, never a fixed "1", because `_one` also covers 21, 31 … in several languages. Chinese (zh, zh-HK) and Klingon (tlh) have only the `_other` form. In Hindi (hi) `_one` also covers 0.

## Term tables per language

Each table lists how the core English terms are translated in that language. A term marked "(unsure)" was chosen by the AI review and needs a native speaker's check (see issue #291).

### Български (bg)

Register: informal "ти" everywhere (ти/те/твой, "Използвай", "Избери"); never formal "вие/ви/Използвайте". Buttons: 2nd person singular imperative ("Запази", "Влез", "Инсталирай", "Премести"), not verbal nouns ("Инсталиране", "Присъединяване"); verbal nouns only for headings, permission names and status.

| English                          | Bulgarian                                                        | Note                                                                      |
| -------------------------------- | ---------------------------------------------------------------- | ------------------------------------------------------------------------- |
| channel                          | канал                                                            |                                                                           |
| sub-channel                      | подканал                                                         |                                                                           |
| server                           | сървър                                                           |                                                                           |
| server browser                   | списък със сървъри                                               | (unsure)                                                                  |
| screen share                     | споделяне на екрана                                              |                                                                           |
| share your screen                | Сподели екрана си                                                | also as dialog title                                                      |
| camera                           | камера                                                           |                                                                           |
| watch party                      | общо гледане                                                     | (unsure) alt. "съвместно гледане"                                         |
| player                           | плейър                                                           |                                                                           |
| playlist                         | плейлист                                                         |                                                                           |
| plugin                           | добавка                                                          | not "плъгин"; Firefox uses "добавки"                                      |
| stage                            | сцена                                                            |                                                                           |
| whisper                          | шепот (noun), шепни (verb)                                       | not "шепнене"                                                             |
| Push-to-talk                     | Push-to-talk                                                     | stays English; not "Натисни и говори"                                     |
| push to mute                     | Push-to-mute                                                     | (unsure) not in keep-English list                                         |
| voice activity                   | гласова активност                                                |                                                                           |
| mute                             | заглуши / заглушен                                               |                                                                           |
| deafen                           | оглуши / оглушен                                                 | fix "Заглушаване / включване на звука"                                    |
| friend                           | приятел                                                          |                                                                           |
| friend request                   | покана за приятелство                                            |                                                                           |
| direct message / private message | лично съобщение                                                  |                                                                           |
| message                          | съобщение                                                        |                                                                           |
| edited                           | редактирано                                                      | the marker on an edited chat message, in brackets                         |
| Message deleted                  | Съобщението е изтрито                                            | placeholder left by a deleted chat message; never "unsent"                |
| notification                     | известие                                                         |                                                                           |
| settings                         | настройки                                                        |                                                                           |
| profile                          | профил                                                           |                                                                           |
| avatar                           | аватар                                                           |                                                                           |
| badge                            | значка                                                           | not "етикет"                                                              |
| overlay                          | наслагване                                                       | (unsure)                                                                  |
| join                             | Влез (button), влизане (noun)                                    | not "Присъединяване"                                                      |
| leave                            | Напусни                                                          | "Излез от" only for views (full screen)                                   |
| connect                          | Свържи се / свързан                                              | not bare "Свържи"                                                         |
| disconnect                       | Прекъсни връзката / без връзка                                   | not "Разкачи", "Връзката е прекратена"                                    |
| certificate                      | сертификат                                                       |                                                                           |
| ban                              | забрана / Забрани                                                | not "Баннване", "Бания", "бан"                                            |
| block (user)                     | блокирай / блокиран                                              | distinct from ban                                                         |
| kick                             | Изгони / изгонване                                               | not "Кик", "Изритване"                                                    |
| move                             | Премести                                                         |                                                                           |
| comment                          | коментар                                                         |                                                                           |
| nickname                         | псевдоним                                                        |                                                                           |
| username                         | потребителско име                                                |                                                                           |
| register                         | Регистрирай се / регистриран                                     |                                                                           |
| admin                            | администратор                                                    | "Админ" ok only in tight menu labels                                      |
| permission                       | разрешение                                                       | not "право/права"                                                         |
| invite                           | покана / Покани                                                  |                                                                           |
| tray                             | системна област                                                  | (unsure) not "трея"                                                       |
| pin                              | Закачи / закачен                                                 | not "фиксира"; for messages/items                                         |
| pin (plugin version)             | Задържи версия / задържане на версия                             | "закачи версия" does not fit                                              |
| ping                             | пинг                                                             | fix untranslated "Ping"                                                   |
| reaction                         | реакция                                                          |                                                                           |
| emoji                            | емоджи                                                           |                                                                           |
| file                             | файл                                                             |                                                                           |
| upload                           | качване / Качи                                                   |                                                                           |
| stream                           | поток                                                            |                                                                           |
| viewer                           | зрител                                                           | "Image viewer" = "Преглед на изображения"                                 |
| live                             | на живо                                                          |                                                                           |
| chat                             | чат                                                              |                                                                           |
| mention                          | споменаване                                                      |                                                                           |
| activity                         | активност                                                        |                                                                           |
| follow                           | Следвай / следване                                               |                                                                           |
| repository                       | хранилище                                                        |                                                                           |
| install                          | Инсталирай                                                       |                                                                           |
| update                           | актуализация / Актуализирай                                      | not "обновление", "Обнови"                                                |
| volume                           | сила на звука                                                    | not bare "Звук"                                                           |
| microphone                       | микрофон                                                         |                                                                           |
| speaker                          | високоговорител (device)                                         | "говорещ" for active talker, "приоритетен говорител" for priority speaker |
| headphones                       | слушалки                                                         |                                                                           |
| noise suppression                | шумопотискане                                                    | not "потискане на шума"                                                   |
| echo cancellation                | премахване на ехото                                              | fix wrong "заглушаване на ехото"                                          |
| hotkey                           | бърз клавиш                                                      |                                                                           |
| shortcut                         | клавишна комбинация                                              | not "пряк път" (that means a file shortcut)                               |
| identity                         | самоличност                                                      | not "идентичност" (unsure)                                                |
| relay                            | реле (релето)                                                    | not "релей"                                                               |
| log                              | дневник                                                          | not "лог", "журнал"                                                       |
| crash report                     | доклад                                                           | not "отчет"                                                               |
| online / offline                 | на линия / не е на линия; "без връзка" for the app being offline | not "онлайн", "офлайн"                                                    |
| peer-to-peer                     | P2P                                                              | keep-English list                                                         |
| root channel                     | основен канал                                                    | not "коренов"                                                             |
| self-view (camera)               | собствен образ                                                   | not "гледка", "изглед"                                                    |
| import / export                  | Импортирай / Експортирай                                         | not "Внеси"                                                               |
| refresh                          | Опресни                                                          | distinct from "Актуализирай"                                              |
| jitter buffer                    | Джитър буфер                                                     | (unsure) alt. "Буфер за джитър"                                           |
| Do Not Disturb                   | Не безпокойте                                                    | (unsure) fixed feature name, only formal form allowed                     |
| keychain                         | ключодържател                                                    | Apple term                                                                |

### Bosanski (bs)

Latin script only. Register: informal "ti" everywhere (tvoj, možeš, izaberi, koristi); never formal "Vi" (vaš, možete, izaberite). Buttons: 2nd person singular imperative ("Sačuvaj", "Pridruži se", "Poveži se"); permission names and status labels use verbal nouns ("Šaptanje", "Izbacivanje").

Bosnian shares most terms with Croatian (hr) but is its own standard. Do not copy Croatian wording where Bosnian differs:

- Ijekavian spelling like Croatian ("vrijeme", "obavještenje", "provjeri"), but "ponovo" (not "ponovno"), "ko" (not "tko"), "šta" for the question word (not "što"), "tačno", "tačka" (not "točno", "točka"), "hiljada" (not "tisuća"), "sedmica" (not "tjedan"), "historija" (not "povijest"), "muzika" (not "glazba"), "procenat" (not "postotak"), "kvalitet" (not "kvaliteta"), "greška" (not "pogreška"), "porodica" (not "obitelj"), "uslov" (not "uvjet").
- International words as in Bosnian Windows and Android: "server" (not "poslužitelj"), "ekran" (not "zaslon"), "računar" (not "računalo"), "sistem" (not "sustav"), "meni" (not "izbornik"), "dugme" (not "gumb"), "interfejs" (not "sučelje"), "opcije" (not "mogućnosti").
- Verbs on -ovati / -isati where Bosnian uses them: "registrovati", "konfigurisati", "definisati", "šifrovati", "kopirati" (not "registrirati", "konfigurirati", "definirati", "šifrirati"). "Instalirati", "ažurirati" and "aktivirati" are the same as in Croatian.
- "Sačuvaj" for save (not "Spremi"), "Otkaži" for cancel (not "Odustani"), "Izaberi" for choose (not "Odaberi").

| English                               | Bosnian                                                | Note                                                                                       |
| ------------------------------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------------------ |
| channel                               | kanal                                                  |                                                                                            |
| sub-channel                           | podkanal                                               |                                                                                            |
| server                                | server                                                 | hr "poslužitelj"                                                                           |
| server browser                        | preglednik servera                                     |                                                                                            |
| screen share                          | dijeljenje ekrana                                      | always "ekran", never "zaslon" (hr)                                                        |
| share your screen                     | Podijeli ekran                                         |                                                                                            |
| camera                                | kamera                                                 |                                                                                            |
| watch party                           | zajedničko gledanje                                    |                                                                                            |
| player                                | plejer                                                 | "mini plejer"; hr "reproduktor" (unsure)                                                   |
| playlist                              | lista za reprodukciju                                  | short tab label "Lista" allowed; hr "popis"                                                |
| plugin                                | dodatak                                                |                                                                                            |
| stage                                 | medijska scena                                         | (unsure)                                                                                   |
| whisper                               | šapat (noun), šaptanje (permission), šapni (button)    |                                                                                            |
| Push-to-talk                          | Push-to-talk                                           | stays English per glossary; "tipka Push-to-talk"                                           |
| voice activity                        | glasovna aktivnost                                     |                                                                                            |
| mute                                  | Isključi mikrofon (self) / Utišaj (others)             | state: "mikrofon isključen" / "utišan"                                                     |
| deafen                                | Isključi zvuk                                          | state: "zvuk isključen"; server: "Isključi zvuk na serveru"                                |
| friend                                | prijatelj                                              |                                                                                            |
| friend request                        | zahtjev za prijateljstvo                               |                                                                                            |
| direct message                        | direktna poruka                                        | hr "izravna"                                                                               |
| private message                       | privatna poruka                                        |                                                                                            |
| message                               | poruka                                                 |                                                                                            |
| edited                                | uređeno                                                | the marker on an edited chat message, in brackets                                          |
| Message deleted                       | Poruka je izbrisana                                    | placeholder left by a deleted chat message                                                 |
| notification                          | obavještenje                                           | hr "obavijest"                                                                             |
| settings                              | postavke                                               |                                                                                            |
| profile                               | profil                                                 |                                                                                            |
| avatar                                | avatar                                                 |                                                                                            |
| badge                                 | značka                                                 |                                                                                            |
| overlay                               | overlay (u igri)                                       | loanword common in gaming (unsure)                                                         |
| join                                  | Pridruži se                                            | permission name "Ulazak"                                                                   |
| leave                                 | Napusti                                                | "Izađi iz" only for views (full screen, large view)                                        |
| connect                               | Poveži se                                              | state "povezan"                                                                            |
| disconnect                            | Prekini vezu                                           | state "nije povezan"                                                                       |
| certificate                           | certifikat                                             |                                                                                            |
| ban                                   | Zabrani (verb), zabrana (noun)                         | not "Banuj"                                                                                |
| kick                                  | Izbaci                                                 |                                                                                            |
| move                                  | Premjesti                                              |                                                                                            |
| comment                               | komentar                                               |                                                                                            |
| nickname                              | nadimak                                                |                                                                                            |
| username                              | korisničko ime                                         |                                                                                            |
| register                              | Registruj se                                           | state "registrovan"; hr "Registriraj se"                                                   |
| admin                                 | administrator / Administracija (menu)                  | not bare "Admin"                                                                           |
| permission                            | dozvola                                                | Bosnian Windows term; hr "dopuštenje"                                                      |
| invite                                | pozivnica (noun), Pozovi (verb)                        |                                                                                            |
| tray                                  | sistemska traka                                        | hr "područje obavijesti" (unsure)                                                          |
| pin                                   | Zakači                                                 | hr "Prikvači"; "Ping" stays "ping"                                                         |
| reaction                              | reakcija                                               |                                                                                            |
| emoji                                 | emoji                                                  |                                                                                            |
| file                                  | datoteka                                               | colloquial "fajl" is not used                                                              |
| upload                                | slanje                                                 | "Ograničenje slanja"                                                                       |
| download                              | preuzimanje                                            |                                                                                            |
| stream                                | prijenos                                               |                                                                                            |
| viewer                                | gledalac                                               | hr "gledatelj"; image viewer: "preglednik slika"                                           |
| live                                  | uživo                                                  |                                                                                            |
| chat                                  | chat                                                   | established loanword                                                                       |
| mention                               | spominjanje                                            |                                                                                            |
| activity                              | aktivnost                                              |                                                                                            |
| follow                                | Prati                                                  |                                                                                            |
| repository                            | repozitorij                                            |                                                                                            |
| install                               | Instaliraj                                             | noun "instalacija"                                                                         |
| update                                | Ažuriraj                                               | noun "ažuriranje"                                                                          |
| volume                                | jačina zvuka                                           | short "jačina"; hr "glasnoća"                                                              |
| microphone                            | mikrofon                                               |                                                                                            |
| speaker                               | zvučnik (device), govornik (person)                    |                                                                                            |
| headphones                            | slušalice                                              |                                                                                            |
| noise suppression                     | potiskivanje šuma                                      |                                                                                            |
| echo cancellation                     | poništavanje eha                                       | hr "jeke"                                                                                  |
| hotkey / shortcut                     | prečica                                                | "prečica na tastaturi" when needed; hr "prečac"                                            |
| keyboard                              | tastatura                                              | hr "tipkovnica"                                                                            |
| favourite / favorite                  | omiljeno; Dodaj u omiljene                             |                                                                                            |
| options                               | opcije                                                 | hr "mogućnosti"                                                                            |
| reset                                 | Vrati na zadano (settings) / Poništi (avatar, comment) |                                                                                            |
| full screen                           | cijeli ekran                                           |                                                                                            |
| save / cancel                         | Sačuvaj / Otkaži                                       | hr "Spremi" / "Odustani"                                                                   |
| error                                 | greška                                                 | hr "pogreška"                                                                              |
| computer                              | računar                                                | hr "računalo"                                                                              |
| system                                | sistem                                                 | hr "sustav"                                                                                |
| menu                                  | meni                                                   | hr "izbornik"                                                                              |
| button                                | dugme                                                  | hr "gumb"                                                                                  |
| past-tense actor (started, invited …) | pokrenuo/la, pozvao/la                                 | "/la" everywhere, also 2nd person (unsure)                                                 |
| you are connected / not connected     | Povezan/a si, Nisi povezan/a                           | short status labels about others ("utišan", "Registrovan") stay masculine generic (unsure) |
| relay                                 | relej                                                  | "bot releja", "Relej servera {{server}}"                                                   |
| online / offline                      | na mreži / van mreže                                   | hr "izvan mreže"                                                                           |
| end-to-end encrypted                  | šifrovano s kraja na kraj                              | (unsure)                                                                                   |
| transport (UDP/TCP)                   | protokol                                               | "prijenos" is reserved for stream                                                          |
| quotation marks                       | „…“                                                    | low-high quotes everywhere                                                                 |
| menu path after "u"                   | u odjeljku Postavke → …                                | keeps the menu name in the nominative                                                      |

### Čeština (cs)

Register: informal "ty" (tykání) everywhere: "tvůj", "připoj se", "vyber"; never "vy/váš" or "-te" imperatives. Past-tense verbs about other people use "(a)": "pozval(a)". Buttons: infinitive ("Uložit", "Připojit se", "Nainstalovat"), not the imperative.

| English              | Czech                             | Note                                                                                                                           |
| -------------------- | --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| channel              | kanál                             |                                                                                                                                |
| sub-channel          | podkanál                          |                                                                                                                                |
| server               | server                            |                                                                                                                                |
| server browser       | prohlížeč serverů                 |                                                                                                                                |
| screen share         | sdílení obrazovky                 |                                                                                                                                |
| share your screen    | sdílet obrazovku                  | not "sdílet vlastní obrazovku"                                                                                                 |
| camera               | kamera                            |                                                                                                                                |
| watch party          | společné sledování                |                                                                                                                                |
| player               | přehrávač                         |                                                                                                                                |
| playlist             | playlist                          | normal loanword (YouTube, Spotify); not "seznam"                                                                               |
| plugin               | plugin (pluginy, pluginů)         | not "doplněk" (that is add-on) (unsure)                                                                                        |
| stage                | pódium                            | (unsure)                                                                                                                       |
| whisper              | šeptat (verb), šeptání (noun)     | permission name uses "Šeptání"                                                                                                 |
| shout                | volat (verb), volání (noun)       | "Voláš na: {{target}}"; whisper vs shout = "šeptání a volání" (unsure)                                                         |
| Push-to-talk         | Push-to-talk                      | stays English, always capitalised, also mid-sentence; "klávesa Push-to-talk"                                                   |
| voice activity       | hlasová aktivita                  |                                                                                                                                |
| mute                 | ztlumit mikrofon                  | state: "ztlumený mikrofon"                                                                                                     |
| deafen               | ztlumit zvuk                      | state: "ztlumený zvuk"; server deafen = "ztlumit zvuk na serveru", not "ohlušit"                                               |
| friend               | přítel (přátelé)                  |                                                                                                                                |
| friend request       | žádost o přátelství               |                                                                                                                                |
| direct message       | přímá zpráva                      |                                                                                                                                |
| private message      | soukromá zpráva                   |                                                                                                                                |
| message              | zpráva                            |                                                                                                                                |
| edited               | upraveno                          | the marker on an edited chat message, in brackets                                                                              |
| Message deleted      | Zpráva smazána                    | placeholder left by a deleted chat message; never "unsent"                                                                     |
| notification         | oznámení                          |                                                                                                                                |
| settings             | nastavení                         |                                                                                                                                |
| profile              | profil                            |                                                                                                                                |
| avatar               | avatar                            |                                                                                                                                |
| badge                | odznak                            |                                                                                                                                |
| overlay              | překrytí                          | Discord: "Překrytí ve hře"; not "overlay"/"překryv" (unsure)                                                                   |
| join                 | připojit se                       | permission "Enter" too, not "vstoupit"                                                                                         |
| leave                | opustit                           |                                                                                                                                |
| connect              | připojit                          |                                                                                                                                |
| disconnect           | odpojit                           |                                                                                                                                |
| certificate          | certifikát                        |                                                                                                                                |
| ban                  | zabanovat (noun: ban, bany)       | "zablokovat" is reserved for Block                                                                                             |
| kick                 | vyhodit                           | button "Vyhodit", not "Vyhoď"                                                                                                  |
| move                 | přesunout                         |                                                                                                                                |
| comment              | komentář                          |                                                                                                                                |
| nickname             | přezdívka                         |                                                                                                                                |
| username             | uživatelské jméno                 |                                                                                                                                |
| register             | registrovat                       |                                                                                                                                |
| admin                | správce; menu/area: správa        | not "Admin"                                                                                                                    |
| permission           | oprávnění                         | Mumble permission names in texts use the grid names in quotes: oprávnění „Zabanovat“, not "právo Ban"                          |
| invite               | pozvánka (noun), pozvat (verb)    |                                                                                                                                |
| tray                 | oznamovací oblast                 | Windows term; not "lišta"                                                                                                      |
| pin                  | připnout                          | "ping" stays "ping"                                                                                                            |
| reaction             | reakce                            |                                                                                                                                |
| emoji                | emoji                             |                                                                                                                                |
| file                 | soubor                            |                                                                                                                                |
| upload (file)        | nahrát                            |                                                                                                                                |
| upload (bandwidth)   | odesílání                         | "limit odesílání", not "nahrávání"                                                                                             |
| stream               | stream                            |                                                                                                                                |
| viewer               | divák (diváci)                    | not "sledující"; image viewer = "prohlížeč obrázků"                                                                            |
| live                 | Živě                              | badge                                                                                                                          |
| chat                 | chat                              |                                                                                                                                |
| mention              | zmínka (noun), zmínit (verb)      |                                                                                                                                |
| activity             | aktivita                          |                                                                                                                                |
| follow               | sledovat                          | "follow system" = "podle systému"                                                                                              |
| repository           | repozitář                         |                                                                                                                                |
| install              | nainstalovat (noun: instalace)    |                                                                                                                                |
| update               | aktualizovat (noun: aktualizace)  |                                                                                                                                |
| volume               | hlasitost                         |                                                                                                                                |
| microphone           | mikrofon                          |                                                                                                                                |
| speaker              | reproduktor; person: mluvčí       | priority speaker = "přednostní řečník"                                                                                         |
| headphones           | sluchátka                         |                                                                                                                                |
| noise suppression    | potlačení šumu                    |                                                                                                                                |
| echo cancellation    | potlačení ozvěny                  |                                                                                                                                |
| push to mute         | ztlumení podržením klávesy        | (unsure)                                                                                                                       |
| hotkey               | klávesová zkratka                 |                                                                                                                                |
| shortcut             | zkratka                           |                                                                                                                                |
| theme                | motiv                             |                                                                                                                                |
| dark                 | tmavý                             |                                                                                                                                |
| light                | světlý (theme); slabý (strength)  |                                                                                                                                |
| tip                  | tip                               |                                                                                                                                |
| wizard               | průvodce                          | "průvodce nastavením"                                                                                                          |
| import               | importovat                        |                                                                                                                                |
| link                 | odkaz; channel link: propojení    |                                                                                                                                |
| favourite / favorite | oblíbené                          | "přidat do oblíbených"                                                                                                         |
| packet inspector     | inspektor paketů                  |                                                                                                                                |
| relay                | relay (masculine: relaye, relayi) | indeclinable in nominative/accusative: "přes relay", "nový relay"; bot = "bot relaye" (unsure: alternative "přenosový server") |
| online / offline     | online / offline                  | indeclinable; capitalised only as a standalone label                                                                           |

### Dansk (da)

Register: informal "du/dig/din", short and plain, sentence case. Buttons: plain imperative ("Gem", "Flyt", "Forbind", "Deltag"); -ere verbs always with accent ("Installér", "Opdatér", "Importér", "Registrér", "Kopiér", "Minimér").

| English                       | Danish                                           | Note                                                                                                                                |
| ----------------------------- | ------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------- |
| channel                       | kanal                                            |                                                                                                                                     |
| sub-channel                   | underkanal                                       |                                                                                                                                     |
| server                        | server (pl. servere)                             |                                                                                                                                     |
| server browser                | serveroversigt                                   | (unsure)                                                                                                                            |
| screen share                  | skærmdeling                                      |                                                                                                                                     |
| share your screen             | del din skærm                                    |                                                                                                                                     |
| camera                        | kamera                                           |                                                                                                                                     |
| watch party                   | fællesvisning                                    | not "Watch party"/"fællesfilm"; (unsure)                                                                                            |
| player                        | afspiller                                        |                                                                                                                                     |
| playlist                      | playliste                                        | as in Spotify da                                                                                                                    |
| plugin                        | plugin (pl. plugins)                             | loanword is normal                                                                                                                  |
| stage                         | scene                                            | (unsure)                                                                                                                            |
| whisper                       | hvisk (verb), hvisken (noun)                     | button "Hvisk"; permission name "Hvisken"                                                                                           |
| Push-to-talk                  | Push-to-talk                                     | stays English; "Push-to-talk-tast"                                                                                                  |
| voice activity                | stemmeaktivitet                                  |                                                                                                                                     |
| mute                          | slå mikrofonen fra; state "mikrofon slået fra"   | not "lydløs"; media/chat mute = "slå lyden fra"                                                                                     |
| deafen                        | slå lyden fra; state "lyd slået fra"             | "Server-døv" → "lyd slået fra af serveren"                                                                                          |
| friend                        | ven (pl. venner)                                 |                                                                                                                                     |
| friend request                | venneanmodning                                   |                                                                                                                                     |
| direct message                | direkte besked                                   |                                                                                                                                     |
| private message               | privat besked                                    |                                                                                                                                     |
| message                       | besked                                           | not "meddelelse"                                                                                                                    |
| edited                        | redigeret                                        | the marker on an edited chat message, in brackets                                                                                   |
| Message deleted               | Besked slettet                                   | placeholder left by a deleted chat message; never "unsent"                                                                          |
| notification                  | notifikation                                     |                                                                                                                                     |
| settings                      | indstillinger                                    |                                                                                                                                     |
| profile                       | profil                                           |                                                                                                                                     |
| avatar                        | avatar                                           |                                                                                                                                     |
| badge                         | mærke                                            | not "badge"; "Beta" badge stays                                                                                                     |
| overlay                       | overlay                                          | loanword; "overlay i spillet"                                                                                                       |
| join                          | deltag (button); "gå ind i" for channels         | "Tilslut" not for join                                                                                                              |
| leave                         | forlad                                           |                                                                                                                                     |
| connect                       | forbind; state "forbundet"                       | not "tilsluttet"                                                                                                                    |
| disconnect                    | afbryd; state "afbrudt"                          | not "koblet fra"                                                                                                                    |
| certificate                   | certifikat                                       |                                                                                                                                     |
| ban                           | udeluk; noun "udelukkelse"                       | not "bandlys"/"banne"                                                                                                               |
| kick                          | smid ud                                          | not "spark"/"smide ud"                                                                                                              |
| move                          | flyt                                             |                                                                                                                                     |
| comment                       | kommentar                                        |                                                                                                                                     |
| nickname                      | kaldenavn                                        |                                                                                                                                     |
| username                      | brugernavn                                       |                                                                                                                                     |
| register                      | registrér; state "registreret"                   |                                                                                                                                     |
| admin                         | administrator; short "admin" ok in badges        |                                                                                                                                     |
| permission                    | tilladelse                                       | not "rettighed"                                                                                                                     |
| invite                        | invitér (verb), invitation (noun)                |                                                                                                                                     |
| tray                          | systembakke                                      | "minimér til systembakken"                                                                                                          |
| pin                           | fastgør; state "fastgjort"                       |                                                                                                                                     |
| reaction                      | reaktion                                         |                                                                                                                                     |
| emoji                         | emoji                                            |                                                                                                                                     |
| file                          | fil                                              |                                                                                                                                     |
| upload                        | upload (noun), upload (verb)                     | "uploadgrænse"                                                                                                                      |
| stream                        | stream                                           | loanword normal in da                                                                                                               |
| viewer                        | seer (pl. seere); image viewer "billedfremviser" |                                                                                                                                     |
| live                          | Live                                             | badge stays English (glossary)                                                                                                      |
| chat                          | chat                                             |                                                                                                                                     |
| mention                       | omtale                                           | "Omtaler dig"                                                                                                                       |
| activity                      | aktivitet                                        |                                                                                                                                     |
| follow                        | følg; "følger"                                   |                                                                                                                                     |
| repository                    | arkiv                                            | not "Repository"                                                                                                                    |
| install                       | installér; state "installeret"                   |                                                                                                                                     |
| update                        | opdatér (verb), opdatering (noun)                |                                                                                                                                     |
| volume                        | lydstyrke                                        |                                                                                                                                     |
| microphone                    | mikrofon                                         |                                                                                                                                     |
| speaker                       | højttaler (device); taler (person speaking)      | "prioriteret taler"                                                                                                                 |
| headphones                    | hovedtelefoner                                   |                                                                                                                                     |
| noise suppression             | støjdæmpning                                     | not "støjundertrykkelse"/"støjreduktion"                                                                                            |
| echo cancellation             | ekkoannullering                                  | not "ekkoundertrykkelse"/"ekkokancellering"; (unsure)                                                                               |
| push to mute                  | Push-to-mute                                     | like Push-to-talk; (unsure)                                                                                                         |
| hotkey                        | genvejstast                                      | list title "Genveje" ok                                                                                                             |
| shortcut                      | genvej                                           |                                                                                                                                     |
| theme                         | tema                                             |                                                                                                                                     |
| dark                          | mørkt                                            | theme                                                                                                                               |
| light                         | lyst                                             | theme; "let" only for strength (blur, level)                                                                                        |
| tip                           | tip (pl. tips)                                   |                                                                                                                                     |
| wizard                        | opsætningsguide                                  |                                                                                                                                     |
| import                        | importér                                         |                                                                                                                                     |
| link                          | link                                             | "linked" = "tilknyttet", not "forbundet"                                                                                            |
| favourite / favorite          | favorit (pl. favoritter)                         |                                                                                                                                     |
| unmute                        | slå mikrofonen til                               |                                                                                                                                     |
| mute for me (local)           | slå lyd fra for mig                              |                                                                                                                                     |
| quotation marks               | »…«                                              | all quotes, incl. technical names (»input«, »auth«)                                                                                 |
| voice (mode, channel, server) | tale                                             | "Tale og lyd", "Forlad tale", "taleserver", "Taleindstillinger"; a person's voice = "stemme"; voice activation = "stemmeaktivering" |
| author (plugin)               | udgiver                                          | not "ophavsmand"; "udgivernøgle" for author key                                                                                     |
| relay                         | relæ                                             |                                                                                                                                     |
| codec                         | kodek (pl. kodekker)                             | plural (unsure)                                                                                                                     |
| pin (version)                 | fastlås; state "fastlåst"                        | "fastgør" only for chats/messages/tiles; unpin = "Frigør"                                                                           |
| join (server card)            | forbind                                          | "Deltag" reads oddly for servers; (unsure)                                                                                          |
| link (channels, verb)         | linke                                            | state "tilknyttet"; (unsure)                                                                                                        |

### Deutsch (de)

Register: informal "du" everywhere ("du/dein/dich", lower case), never "Sie/Ihr"; checked, no formal address found. Buttons: infinitive ("Speichern", "Beitreten", "Verbinden"), not imperative.

| English                            | German                             | Note                                                                                                              |
| ---------------------------------- | ---------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| channel                            | Kanal                              | voice channel = Sprachkanal                                                                                       |
| sub-channel                        | Unterkanal                         |                                                                                                                   |
| server                             | Server                             |                                                                                                                   |
| server browser                     | Serverbrowser                      |                                                                                                                   |
| screen share                       | Bildschirmfreigabe                 |                                                                                                                   |
| share your screen                  | Bildschirm freigeben               | verb "freigeben", not "teilen"                                                                                    |
| camera                             | Kamera                             |                                                                                                                   |
| watch party                        | Watch-Party                        | with hyphen, not "Watch Party" (unsure)                                                                           |
| player                             | Player                             | compounds: Videoplayer, Miniplayer                                                                                |
| playlist                           | Playlist                           | as Spotify/YouTube DE                                                                                             |
| plugin                             | Plugin                             |                                                                                                                   |
| stage                              | Bühne                              |                                                                                                                   |
| whisper                            | Flüstern                           |                                                                                                                   |
| Push-to-talk                       | Push-to-Talk                       | German capitalisation, as in most strings; "Push-to-Talk-Taste" (unsure)                                          |
| voice activity                     | Sprachaktivierung                  | the talk mode; "Sprachaktivität" only for the event chip                                                          |
| mute                               | Stummschalten                      | state: stummgeschaltet                                                                                            |
| deafen                             | Taubschalten                       | one word; state: taubgeschaltet; noun Taubschaltung (unsure)                                                      |
| friend                             | Freund                             | plural Freunde                                                                                                    |
| friend request                     | Freundschaftsanfrage               |                                                                                                                   |
| direct message                     | Direktnachricht                    |                                                                                                                   |
| private message                    | Privatnachricht                    | one word, not "Private Nachricht"                                                                                 |
| message                            | Nachricht                          |                                                                                                                   |
| edited                             | bearbeitet                         | the marker on an edited chat message, in brackets                                                                 |
| Message deleted                    | Nachricht gelöscht                 | placeholder left by a deleted chat message; never "unsent"                                                        |
| notification                       | Benachrichtigung                   |                                                                                                                   |
| settings                           | Einstellungen                      |                                                                                                                   |
| profile                            | Profil                             |                                                                                                                   |
| avatar                             | Avatar                             |                                                                                                                   |
| badge                              | Abzeichen                          |                                                                                                                   |
| overlay                            | Overlay                            | in-game overlay = In-Game-Overlay (not "Ingame")                                                                  |
| join                               | Beitreten                          |                                                                                                                   |
| leave                              | Verlassen                          |                                                                                                                   |
| connect                            | Verbinden                          |                                                                                                                   |
| disconnect                         | Trennen                            | state: getrennt; activity: "hat die Verbindung getrennt"                                                          |
| certificate                        | Zertifikat                         |                                                                                                                   |
| ban                                | Sperren                            | noun Sperrung, Sperrliste; not "Bannen"                                                                           |
| kick                               | Kicken                             | as Discord DE                                                                                                     |
| move                               | Verschieben                        |                                                                                                                   |
| comment                            | Kommentar                          |                                                                                                                   |
| nickname                           | Spitzname                          |                                                                                                                   |
| username                           | Benutzername                       |                                                                                                                   |
| user                               | Benutzer                           | never "Nutzer"; also "Mumcord-Benutzer", "Blockierte Benutzer"                                                    |
| user panel                         | Benutzerbereich                    | bottom-left area (unsure)                                                                                         |
| register                           | Registrieren                       |                                                                                                                   |
| admin                              | Admin                              | Verwaltung for "administration"                                                                                   |
| permission                         | Berechtigung                       | not "Recht/Rechte" in admin rules tab (unsure)                                                                    |
| invite                             | Einladung                          | verb: einladen                                                                                                    |
| tray                               | Infobereich                        | Windows DE term; "Tray" only in search terms                                                                      |
| pin                                | Anheften                           | state: angeheftet; "Ping" stays Ping                                                                              |
| reaction                           | Reaktion                           |                                                                                                                   |
| emoji                              | Emoji                              |                                                                                                                   |
| file                               | Datei                              |                                                                                                                   |
| file sharing                       | Dateifreigabe                      | not "Dateiaustausch"                                                                                              |
| upload                             | Hochladen                          | noun/bandwidth: Upload (Upload-Limit)                                                                             |
| stream                             | Stream                             |                                                                                                                   |
| viewer                             | Zuschauer                          | image viewer = Bildbetrachter                                                                                     |
| live                               | Live                               |                                                                                                                   |
| chat                               | Chat                               |                                                                                                                   |
| voice (settings area, wizard step) | Sprache                            | "Sprache & Audio" (unsure: clashes with Sprache = language)                                                       |
| voice (connection)                 | Sprachchat                         | "Sprachchat verlassen", "Sprachchat: {{channel}}"                                                                 |
| relay                              | Relay                              | neuter: das Relay                                                                                                 |
| online / offline                   | online / Online, offline / Offline | kept English, as Discord DE                                                                                       |
| mention                            | Erwähnung                          |                                                                                                                   |
| activity                           | Aktivität                          |                                                                                                                   |
| follow                             | Folgen                             |                                                                                                                   |
| repository                         | Quelle                             | plugin repository only (unsure); source-code repo of a library/plugin stays "Repository"; source code = Quellcode |
| install                            | Installieren                       |                                                                                                                   |
| update                             | Update                             | noun; button/verb: Aktualisieren                                                                                  |
| volume                             | Lautstärke                         |                                                                                                                   |
| microphone                         | Mikrofon                           |                                                                                                                   |
| speaker                            | Lautsprecher                       | device; person speaking = Sprecher                                                                                |
| headphones                         | Kopfhörer                          |                                                                                                                   |
| noise suppression                  | Rauschunterdrückung                |                                                                                                                   |
| echo cancellation                  | Echounterdrückung                  |                                                                                                                   |
| push to mute                       | Push-to-Mute                       | (unsure)                                                                                                          |
| hotkey                             | Tastenkürzel                       |                                                                                                                   |
| shortcut                           | Tastenkürzel                       |                                                                                                                   |
| theme                              | Design                             |                                                                                                                   |
| dark                               | Dunkel                             |                                                                                                                   |
| light                              | Hell                               | theme; strength = Leicht/Schwach                                                                                  |
| tip                                | Tipp                               |                                                                                                                   |
| wizard                             | Einrichtungsassistent              |                                                                                                                   |
| import                             | Importieren                        |                                                                                                                   |
| link                               | Link                               | channel link = Verknüpfung (not "Verbindung")                                                                     |
| favourite / favorite               | Favorit                            |                                                                                                                   |
| link channels                      | Verknüpfen                         | admin "Links" tab = Verknüpfungen                                                                                 |
| ellipsis                           | "Importieren…"                     | no space before "…"; only a range like "Alt+1 … Alt+9" keeps spaces                                               |
| quotes                             | „…“                                | German quotes everywhere; apostrophe stays straight ' ("Los geht's")                                              |

### Ελληνικά (el)

Register: informal singular "εσύ" (σου, imperative "Διάλεξε", "Μπες"); never "εσείς"/"σας". Buttons: verbal noun, as in Windows/Android Greek ("Σύνδεση", "Αποθήκευση", "Εγκατάσταση"), not an imperative.

| English              | Greek                      | Note                                                                     |
| -------------------- | -------------------------- | ------------------------------------------------------------------------ |
| channel              | κανάλι                     |                                                                          |
| sub-channel          | υποκανάλι                  |                                                                          |
| server               | διακομιστής                |                                                                          |
| server browser       | λίστα διακομιστών          | (unsure)                                                                 |
| screen share         | κοινή χρήση οθόνης         |                                                                          |
| share your screen    | κοινή χρήση της οθόνης σου | verb in sentences: "μοιράσου την οθόνη σου"                              |
| camera               | κάμερα                     |                                                                          |
| watch party          | κοινή προβολή              |                                                                          |
| player               | πρόγραμμα αναπαραγωγής     |                                                                          |
| playlist             | λίστα αναπαραγωγής         | not just "λίστα"                                                         |
| plugin               | πρόσθετο                   |                                                                          |
| stage                | σκηνή                      |                                                                          |
| whisper              | ψίθυρος                    | verb ψιθυρίζω; not "ψιθύρισμα"                                           |
| shout                | φώναγμα                    | verb φωνάζω; not "φωνή" (= voice) (unsure)                               |
| Push-to-talk         | Push-to-talk               | stays English                                                            |
| voice activity       | ανίχνευση φωνής            | Mumble mode name; not "δραστηριότητα φωνής" (unsure)                     |
| mute                 | σίγαση                     | state: "σε σίγαση"                                                       |
| deafen               | κώφωση                     | state: "σε κώφωση"; not "κλείσιμο ήχου" (unsure)                         |
| friend               | φίλος                      |                                                                          |
| friend request       | αίτημα φιλίας              |                                                                          |
| direct message       | άμεσο μήνυμα               |                                                                          |
| private message      | ιδιωτικό μήνυμα            |                                                                          |
| message              | μήνυμα                     |                                                                          |
| edited               | επεξεργασμένο              | the marker on an edited chat message, in brackets                        |
| Message deleted      | Το μήνυμα διαγράφηκε       | placeholder left by a deleted chat message; never "unsent"               |
| notification         | ειδοποίηση                 |                                                                          |
| settings             | ρυθμίσεις                  |                                                                          |
| profile              | προφίλ                     |                                                                          |
| avatar               | άβαταρ                     | Greek spelling, as Discord; not "avatar"                                 |
| badge                | σήμα                       | not "έμβλημα"                                                            |
| overlay              | επικάλυψη                  | as Discord; not "overlay"                                                |
| join                 | συμμετοχή                  | Mumble "Enter" permission: "είσοδος"                                     |
| leave                | αποχώρηση                  | full screen/large view: "έξοδος"                                         |
| connect              | σύνδεση                    |                                                                          |
| disconnect           | αποσύνδεση                 |                                                                          |
| certificate          | πιστοποιητικό              |                                                                          |
| ban                  | αποκλεισμός                | server ban; plural "αποκλεισμοί", not "αποκλείσεις"                      |
| block (personal)     | μπλοκάρισμα                | "μπλοκαρισμένος", unblock "ξεμπλοκάρισμα"; must differ from ban (unsure) |
| kick                 | αποβολή                    | as Discord; not "απομάκρυνση"/"διώξιμο"                                  |
| move                 | μετακίνηση                 | not "μεταφορά"                                                           |
| comment              | σχόλιο                     |                                                                          |
| nickname             | ψευδώνυμο                  |                                                                          |
| username             | όνομα χρήστη               |                                                                          |
| register             | εγγραφή                    |                                                                          |
| admin                | διαχειριστής               |                                                                          |
| permission           | δικαίωμα                   | also for plugins; not "άδεια"                                            |
| invite               | πρόσκληση                  |                                                                          |
| tray                 | δίσκος συστήματος          | (unsure) Windows says "περιοχή ειδοποιήσεων"                             |
| pin                  | καρφίτσωμα                 | "καρφιτσωμένο"; "Ping" stays Ping                                        |
| reaction             | αντίδραση                  |                                                                          |
| emoji                | emoji                      |                                                                          |
| file                 | αρχείο                     |                                                                          |
| upload               | μεταφόρτωση                | (unsure) "αποστολή" also common for bandwidth                            |
| stream               | ροή                        | Twitch "player…" string still untranslated English                       |
| viewer               | θεατής                     | image viewer: "προβολή εικόνων"                                          |
| live                 | Ζωντανά                    | badge                                                                    |
| chat                 | συνομιλία                  |                                                                          |
| mention              | αναφορά                    |                                                                          |
| activity             | δραστηριότητα              |                                                                          |
| follow               | ακολούθηση                 |                                                                          |
| repository           | αποθετήριο                 |                                                                          |
| install              | εγκατάσταση                |                                                                          |
| update               | ενημέρωση                  |                                                                          |
| volume               | ένταση                     |                                                                          |
| microphone           | μικρόφωνο                  |                                                                          |
| speaker (device)     | ηχεία                      |                                                                          |
| speaker (person)     | ομιλητής                   |                                                                          |
| headphones           | ακουστικά                  |                                                                          |
| noise suppression    | καταστολή θορύβου          |                                                                          |
| echo cancellation    | ακύρωση ηχούς              |                                                                          |
| push to mute         | πάτα για σίγαση            | (unsure)                                                                 |
| hotkey               | συντόμευση                 | same as shortcut                                                         |
| shortcut             | συντόμευση                 |                                                                          |
| theme                | θέμα                       |                                                                          |
| dark                 | σκούρο                     |                                                                          |
| light (theme)        | ανοιχτό                    | not "φωτεινό"                                                            |
| light (strength)     | ελαφρύ                     | agrees with noun                                                         |
| tip                  | συμβουλή                   |                                                                          |
| wizard               | οδηγός ρύθμισης            |                                                                          |
| import               | εισαγωγή                   |                                                                          |
| link                 | σύνδεσμος                  | linked channels: "σύνδεση καναλιών"                                      |
| favourite / favorite | αγαπημένο                  |                                                                          |
| Beta                 | Beta                       | badge stays Latin                                                        |
| relay                | ρελέ                       | neuter, indeclinable; not "αναμεταδότης" or English "relay"              |
| peer-to-peer         | P2P                        | section title "Ομότιμες συνδέσεις P2P" (unsure)                          |
| side panel           | πλαϊνό πάνελ               |                                                                          |
| positional audio     | χωρικός ήχος               | (unsure)                                                                 |
| plugin (genitive)    | πρόσθετου / πρόσθετων      | not "προσθέτου"                                                          |

### Español (es)

Register: informal "tú" everywhere ("Únete", "tu pantalla"), never "usted"/"vosotros"; neutral Spanish, Spain spelling ("vídeo"). Buttons: infinitive ("Unirse", "Guardar", "Silenciar"); hints and instructions use the tú imperative ("Únete a un canal…").

| English              | Spanish                            | Note                                                                                    |
| -------------------- | ---------------------------------- | --------------------------------------------------------------------------------------- |
| channel              | canal                              |                                                                                         |
| sub-channel          | subcanal                           |                                                                                         |
| server               | servidor                           |                                                                                         |
| server browser       | explorador de servidores           |                                                                                         |
| screen share         | pantalla compartida                | verb: compartir pantalla                                                                |
| share your screen    | compartir tu pantalla              |                                                                                         |
| camera               | cámara                             |                                                                                         |
| watch party          | sesión de visionado                | not English "watch party" (unsure)                                                      |
| player               | reproductor                        |                                                                                         |
| playlist             | lista de reproducción              | "lista" when space is short                                                             |
| plugin               | plugin (pl. plugins)               | drop "complemento"                                                                      |
| stage                | escenario                          |                                                                                         |
| whisper              | susurrar / susurro                 |                                                                                         |
| Push-to-talk         | Push-to-talk                       | stays English per glossary; not "pulsar para hablar"                                    |
| voice activity       | actividad de voz                   |                                                                                         |
| mute                 | silenciar / silenciado             |                                                                                         |
| deafen               | ensordecer / ensordecido           | as Discord ES                                                                           |
| friend               | amigo                              |                                                                                         |
| friend request       | solicitud de amistad               |                                                                                         |
| direct message       | mensaje directo                    |                                                                                         |
| private message      | mensaje privado                    |                                                                                         |
| message              | mensaje                            |                                                                                         |
| edited               | editado                            | the marker on an edited chat message, in brackets                                       |
| Message deleted      | Mensaje eliminado                  | placeholder left by a deleted chat message; never "unsent"                              |
| notification         | notificación                       |                                                                                         |
| settings             | ajustes                            | Windows ES uses "Configuración"; keep "ajustes" (Android/iOS)                           |
| profile              | perfil                             |                                                                                         |
| avatar               | avatar                             |                                                                                         |
| badge                | insignia                           |                                                                                         |
| overlay              | superposición                      | drop "overlay"                                                                          |
| join                 | unirse                             | Mumble permission "Enter" may stay "Entrar"                                             |
| leave                | salir                              |                                                                                         |
| connect              | conectar / conectado               |                                                                                         |
| disconnect           | desconectar / desconectado         |                                                                                         |
| certificate          | certificado                        |                                                                                         |
| ban                  | banear / baneo (pl. baneos)        | as Discord ES; drop "prohibir", "vetar" (unsure)                                        |
| kick                 | expulsar                           |                                                                                         |
| move                 | mover                              |                                                                                         |
| comment              | comentario                         |                                                                                         |
| nickname             | apodo                              |                                                                                         |
| username             | nombre de usuario                  |                                                                                         |
| register             | registrarse / registrado           |                                                                                         |
| admin                | administración / administrador     | "Admin" menu → "Administración"                                                         |
| permission           | permiso                            |                                                                                         |
| invite               | invitar / invitación               |                                                                                         |
| tray                 | bandeja del sistema                | "bandeja" when short                                                                    |
| pin                  | fijar / fijado                     |                                                                                         |
| reaction             | reacción                           |                                                                                         |
| emoji                | emoji                              |                                                                                         |
| file                 | archivo                            |                                                                                         |
| upload               | subir / subida                     |                                                                                         |
| stream               | transmisión                        | not "flujo"                                                                             |
| viewer               | espectador                         | screen-share viewers; image viewer = "visor"                                            |
| live                 | en directo                         | Latin America says "en vivo"; not used                                                  |
| chat                 | chat                               |                                                                                         |
| mention              | mención / mencionar                |                                                                                         |
| activity             | actividad                          |                                                                                         |
| follow               | seguir                             |                                                                                         |
| repository           | repositorio                        |                                                                                         |
| install              | instalar                           |                                                                                         |
| update               | actualizar / actualización         |                                                                                         |
| volume               | volumen                            |                                                                                         |
| microphone           | micrófono                          |                                                                                         |
| speaker              | altavoz (device) / orador (person) | Latin America: "parlante"/"bocina"                                                      |
| headphones           | auriculares                        | Latin America often "audífonos"                                                         |
| noise suppression    | supresión de ruido                 |                                                                                         |
| echo cancellation    | cancelación de eco                 |                                                                                         |
| push to mute         | pulsar para silenciar              | (unsure)                                                                                |
| hotkey               | atajo                              |                                                                                         |
| shortcut             | atajo (de teclado)                 |                                                                                         |
| theme                | tema                               |                                                                                         |
| dark                 | oscuro                             |                                                                                         |
| light                | claro                              | theme sense; "ligero/suave" for strength levels                                         |
| tip                  | consejo                            |                                                                                         |
| wizard               | asistente                          |                                                                                         |
| import               | importar                           |                                                                                         |
| link                 | enlace / enlazar                   |                                                                                         |
| favourite / favorite | favorito                           |                                                                                         |
| sign in / log in     | iniciar sesión                     | recurring, keep consistent                                                              |
| reset                | restablecer                        | recurring, keep consistent                                                              |
| relay                | relé                               | mumpeer relay; "servidor de retransmisión" or English "relay" are alternatives (unsure) |
| computer             | ordenador                          | Spain usage; not "equipo" (which also means "team")                                     |
| Root channel         | canal raíz                         | not "canal Root"                                                                        |
| peer-to-peer         | peer-to-peer                       | English loanword; "P2P" when short (unsure)                                             |
| quotes               | «…»                                | Spanish angle quotes in UI text, no straight quotes                                     |

### Eesti (et)

Register: informal "sina" (sa/sinu, verbs in 2nd person singular), never "teie". Buttons: 2nd person singular imperative, as short as possible ("Salvesta", "Liitu", "Ühendu"); permission names may stay in the da-infinitive ("Siseneda", "Keelata").

| English              | Estonian                     | Note                                                                               |
| -------------------- | ---------------------------- | ---------------------------------------------------------------------------------- |
| channel              | kanal                        |                                                                                    |
| sub-channel          | alamkanal                    |                                                                                    |
| server               | server                       |                                                                                    |
| server browser       | serverisirvija               | (unsure)                                                                           |
| screen share         | ekraani jagamine             | compound "ekraanijagamise" OK in genitive attributes                               |
| share your screen    | jaga oma ekraani             |                                                                                    |
| camera               | kaamera                      |                                                                                    |
| watch party          | ühisvaatamine                |                                                                                    |
| player               | pleier                       | media player; not "mängija" (= game player) or "meelerdur"                         |
| playlist             | esitusloend                  |                                                                                    |
| plugin               | plugin                       | pl. "pluginad"; not "pistikprogramm"                                               |
| stage                | lava                         | (unsure)                                                                           |
| whisper              | sosista / sosistamine        | verb / noun                                                                        |
| Push-to-talk         | Push-to-talk                 | stays English per glossary; not "Vajuta ja räägi"; "Push-to-talk-klahv"            |
| voice activity       | hääleaktiivsus               | not "hääletegevus"                                                                 |
| mute                 | vaigista / vaigistatud       | not "summuta"                                                                      |
| deafen               | kurdista / kurdistatud       | "Kurdista / lõpeta kurdistamine"; not "summuta" (unsure)                           |
| friend               | sõber                        |                                                                                    |
| friend request       | sõbrakutse                   |                                                                                    |
| direct message       | privaatsõnum                 | same as private message                                                            |
| private message      | privaatsõnum                 |                                                                                    |
| message              | sõnum                        |                                                                                    |
| edited               | muudetud                     | the marker on an edited chat message, in brackets                                  |
| Message deleted      | Sõnum kustutatud             | placeholder left by a deleted chat message; never "unsent"                         |
| notification         | teavitus                     |                                                                                    |
| settings             | seaded                       |                                                                                    |
| profile              | profiil                      |                                                                                    |
| avatar               | avatar                       |                                                                                    |
| badge                | märk                         |                                                                                    |
| overlay              | kattekiht                    | not "ülekate"                                                                      |
| join                 | liitu                        | "Siseneda" only for the Enter permission                                           |
| leave                | lahku                        | "välju" for views/full screen                                                      |
| connect              | ühendu                       | intransitive; not "Ühenda" on connect buttons; state "ühendatud"                   |
| disconnect           | katkesta ühendus             | state "ühendus katkenud"                                                           |
| certificate          | sertifikaat                  |                                                                                    |
| ban                  | keelusta / keeld             | verb / noun (pl. "keelud")                                                         |
| kick                 | viska välja                  | not "Eemalda" (clashes with remove) (unsure)                                       |
| move                 | teisalda                     | not "liiguta"                                                                      |
| comment              | kommentaar                   |                                                                                    |
| nickname             | hüüdnimi                     |                                                                                    |
| username             | kasutajanimi                 |                                                                                    |
| register             | registreeru / registreeritud | "registreeri" when an admin registers someone                                      |
| admin                | admin / haldus               | "admin" as role, "haldus" for administration                                       |
| permission           | õigus                        | pl. "õigused"; not "load"                                                          |
| invite               | kutse / kutsu                | noun / verb                                                                        |
| tray                 | salv                         | "süsteemisalv" in full sentences                                                   |
| pin                  | kinnita / kinnitatud         |                                                                                    |
| reaction             | reaktsioon                   |                                                                                    |
| emoji                | emoji                        |                                                                                    |
| file                 | fail                         |                                                                                    |
| upload               | üleslaadimine / laadi üles   |                                                                                    |
| stream               | voog                         | fix typo "Voja" → "Voo"                                                            |
| viewer               | vaataja                      | "pildivaatur" for the image viewer tool                                            |
| live                 | otse                         | broadcast badge "OTSE" style                                                       |
| chat                 | vestlus                      |                                                                                    |
| mention              | mainimine / maini            |                                                                                    |
| activity             | tegevus                      |                                                                                    |
| follow               | jälgi                        | "järgi süsteemi" for theme/language                                                |
| repository           | hoidla                       |                                                                                    |
| install              | paigalda                     | not "installi"                                                                     |
| update               | uuendus / uuenda             | not "värskendus/värskenda" (keep "värskenda" only for refresh)                     |
| volume               | helitugevus                  |                                                                                    |
| microphone           | mikrofon                     |                                                                                    |
| speaker              | kõlar                        | device; "kõneleja" for a person speaking, "eelisrääkija" for priority speaker      |
| headphones           | kõrvaklapid                  |                                                                                    |
| noise suppression    | mürasummutus                 | not "müravaigistus", "müravähendus"                                                |
| echo cancellation    | kajasummutus                 | not "kaja summutamine"                                                             |
| push to mute         | vajuta vaigistamiseks        | (unsure)                                                                           |
| hotkey               | kiirklahv                    |                                                                                    |
| shortcut             | kiirklahv                    |                                                                                    |
| theme                | teema                        |                                                                                    |
| dark                 | tume                         |                                                                                    |
| light                | hele                         | theme; "nõrk" for blur/noise strength                                              |
| tip                  | näpunäide                    |                                                                                    |
| wizard               | seadistusviisard             |                                                                                    |
| import               | impordi / importimine        |                                                                                    |
| link                 | link / lingi                 | channel links: "lingid", not "seosed"                                              |
| favourite / favorite | lemmik                       |                                                                                    |
| relay                | releeserver                  | "releebot" for the bot; "releeandmed" for relay data (unsure)                      |
| peer-to-peer         | P2P                          | "P2P-režiim", "P2P-ühendus"; "otseühendus" for direct connections (unsure)         |
| crash report         | kokkujooksmise aruanne       | "krahhiaruanne" is a shorter alternative (unsure)                                  |
| group                | rühm                         | not "grupp"                                                                        |
| codec                | kodek                        | not "koodek"                                                                       |
| cancel               | loobu                        | dialog buttons; "tühista" only for a running task                                  |
| online / offline     | võrgus / pole võrgus         | person status; "võrguühenduseta" for the app without internet; not "sisse logitud" |
| quotes               | „…“                          | straight apostrophe in foreign-name endings: "Mumble'i"                            |

### Suomi (fi)

Register: informal "sinä" (2nd person singular, usually only as the verb ending: "olet", "sinun asetuksesi"); never formal "Te"/"Olette". Buttons: imperative 2nd person singular ("Liity", "Tallenna", "Yhdistä"); permission names and list labels use nouns, not infinitives ("Kuiskaus", not "Kuiskata").

| English              | Finnish                                      | Note                                                                                     |
| -------------------- | -------------------------------------------- | ---------------------------------------------------------------------------------------- |
| channel              | kanava                                       | "kanavalle/kanavalla"                                                                    |
| sub-channel          | alikanava                                    |                                                                                          |
| server               | palvelin                                     |                                                                                          |
| server browser       | palvelinselain                               |                                                                                          |
| screen share         | näytön jako                                  | compound "näytönjako-" in compounds                                                      |
| share your screen    | jaa näyttösi                                 | not "jaa oma näyttösi"                                                                   |
| camera               | kamera                                       |                                                                                          |
| watch party          | yhteiskatselu                                |                                                                                          |
| player               | soitin                                       | "Soittimen säätimet", not "valitsimet"                                                   |
| playlist             | soittolista                                  |                                                                                          |
| plugin               | lisäosa                                      | not "laajennus"/"liitännäinen"                                                           |
| stage                | lava                                         | (unsure)                                                                                 |
| whisper              | kuiskaus (noun) / kuiskaa (verb)             | permission name = "Kuiskaus"                                                             |
| Push-to-talk         | Push-to-talk                                 | stays English per glossary; not "Puhu painamalla"; "Push-to-talk-näppäin"                |
| voice activity       | puheaktivointi                               | VAD mode; "puheaktiivisuus" only for events (unsure)                                     |
| mute                 | mykistä / mykistetty                         |                                                                                          |
| deafen               | hiljennä kuulokkeet / kuulokkeet hiljennetty | not "mykistä kuulokkeet", "kuurouta", "hiljennä kuuntelu" (unsure)                       |
| friend               | kaveri                                       |                                                                                          |
| friend request       | kaveripyyntö                                 |                                                                                          |
| direct message       | yksityisviesti                               | same as private message                                                                  |
| private message      | yksityisviesti                               |                                                                                          |
| message              | viesti                                       |                                                                                          |
| edited               | muokattu                                     | the marker on an edited chat message, in brackets                                        |
| Message deleted      | Viesti poistettu                             | placeholder left by a deleted chat message; never "unsent"                               |
| notification         | ilmoitus                                     |                                                                                          |
| settings             | asetukset                                    |                                                                                          |
| profile              | profiili                                     |                                                                                          |
| avatar               | profiilikuva                                 | not "avatar"                                                                             |
| badge                | merkki                                       |                                                                                          |
| overlay              | peittokuva                                   | "pelinsisäinen peittokuva"; not "pelinaikainen"                                          |
| join                 | liity                                        |                                                                                          |
| leave                | poistu                                       |                                                                                          |
| connect              | yhdistä / yhdistetty                         |                                                                                          |
| disconnect           | katkaise yhteys / yhteys katkaistu           |                                                                                          |
| certificate          | varmenne                                     | fix typo "varennetta"                                                                    |
| ban                  | anna porttikielto / porttikielto             | as Discord fi; "Estä" is reserved for block; not "bannata"                               |
| kick                 | potkaise                                     | permission name "Potkaisu"                                                               |
| move                 | siirrä                                       |                                                                                          |
| comment              | kommentti                                    |                                                                                          |
| nickname             | lempinimi                                    |                                                                                          |
| username             | käyttäjänimi                                 |                                                                                          |
| register             | rekisteröidy / rekisteröitynyt               |                                                                                          |
| admin                | ylläpito / ylläpitäjä                        | area = ylläpito, person = ylläpitäjä; not "Admin"                                        |
| permission           | oikeus / oikeudet                            | not "luvat", "käyttöoikeudet"                                                            |
| invite               | kutsu                                        |                                                                                          |
| tray                 | ilmoitusalue                                 | as Windows fi                                                                            |
| pin                  | kiinnitä / kiinnitetty                       |                                                                                          |
| reaction             | reaktio                                      |                                                                                          |
| emoji                | emoji                                        |                                                                                          |
| file                 | tiedosto                                     |                                                                                          |
| upload               | lähetys / lähetä                             |                                                                                          |
| stream               | lähetys                                      | fix "Stripin" → "Lähetyksen tiedot"                                                      |
| viewer               | katsoja                                      | image viewer = "kuvankatselu"                                                            |
| live                 | Suorana                                      | Yle/Areena use "Suora"; not "Livenä" (unsure)                                            |
| chat                 | chat                                         | loanword is the normal word ("chatti" in inflection: "chattiin")                         |
| mention              | maininta / mainitse                          |                                                                                          |
| activity             | toiminta                                     | not "toiminto" (= function); "Toimintahistoria" ok                                       |
| follow               | seuraa                                       |                                                                                          |
| repository           | arkisto                                      | plugin repositories; "lähdekoodivarasto" only for source code licences                   |
| install              | asenna / asennus                             |                                                                                          |
| update               | päivitä / päivitys                           |                                                                                          |
| volume               | äänenvoimakkuus                              |                                                                                          |
| microphone           | mikrofoni                                    |                                                                                          |
| speaker              | kaiutin (device) / puhuja (person)           |                                                                                          |
| headphones           | kuulokkeet                                   |                                                                                          |
| noise suppression    | kohinanvaimennus                             |                                                                                          |
| echo cancellation    | kaiunpoisto                                  |                                                                                          |
| push to mute         | Push-to-mute                                 | (unsure) follows Push-to-talk rule                                                       |
| hotkey               | pikanäppäin                                  |                                                                                          |
| shortcut             | pikanäppäin                                  | same as hotkey                                                                           |
| theme                | teema                                        |                                                                                          |
| dark                 | tumma                                        |                                                                                          |
| light                | vaalea (theme) / kevyt (strength)            |                                                                                          |
| tip                  | vinkki                                       |                                                                                          |
| wizard               | ohjattu käyttöönotto                         | not "asennusvelho"/"käyttöönottoavustaja" (unsure)                                       |
| import               | tuo                                          |                                                                                          |
| link                 | linkki                                       | channel link verb: "linkitä"                                                             |
| favourite / favorite | suosikki                                     |                                                                                          |
| ping                 | ping                                         | gaming loanword; not "Viive" for ping (latency stays "viive")                            |
| block                | estä / estetty / poista esto                 |                                                                                          |
| priority speaker     | etusijapuhuja                                |                                                                                          |
| relay                | välityspalvelin                              | mumpeer relay; bot = "välitysbotti"; short chip "Välitys"; not "rele"/"välitin" (unsure) |
| peer-to-peer         | vertaisyhteys                                | "vertaisyhteydet", "vertaisyhteystila"; not "Peer-to-peer"                               |
| chat request         | keskustelupyyntö                             | also "keskustelusuostumus" for chat consent; "chat" stays for chat itself (unsure)       |
| online               | paikalla                                     | not "online-tilassa"                                                                     |
| deny (permission)    | kiellä / kielletty                           | "Estä" is block only                                                                     |
| revocation list      | mitätöintilista                              | (unsure)                                                                                 |
| quotation marks      | ”…”                                          | Finnish style, both marks U+201D                                                         |

### Français (fr)

Register: informal "tu" everywhere (as Discord FR), never "vous"; sentence case; typographic apostrophe ’ and a non-breaking space U+00A0 (never U+202F) before : ; ? ! » and after «; quotes « … »; ellipsis “…”. Buttons: infinitive ("Rejoindre", "Enregistrer", "Couper le micro"); instructions in running text use the "tu" imperative ("Rejoins un salon vocal…").

| English              | French                          | Note                                                                                                                                                    |
| -------------------- | ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| channel              | salon                           | as Discord FR ("salon vocal"); not "canal/canaux"                                                                                                       |
| sub-channel          | sous-salon                      | not "sous-canal"                                                                                                                                        |
| server               | serveur                         |                                                                                                                                                         |
| server browser       | navigateur de serveurs          | (unsure)                                                                                                                                                |
| screen share         | partage d’écran                 |                                                                                                                                                         |
| share your screen    | partager ton écran              |                                                                                                                                                         |
| camera               | caméra                          |                                                                                                                                                         |
| watch party          | soirée de visionnage            | feminine; not "watch party"/"party" (unsure)                                                                                                            |
| player               | lecteur                         | image viewer = visionneuse                                                                                                                              |
| playlist             | playlist                        | normal French loanword (YouTube/Spotify FR), feminine                                                                                                   |
| plugin               | plugin                          | loanword, masculin; "module" also possible (unsure)                                                                                                     |
| stage                | scène                           | media stage area (unsure)                                                                                                                               |
| whisper              | chuchoter / chuchotement        | verb / noun                                                                                                                                             |
| Push-to-talk         | Push-to-talk                    | stays English; "touche Push-to-talk"                                                                                                                    |
| voice activity       | activité vocale                 |                                                                                                                                                         |
| mute                 | couper le micro / micro coupé   | own mic; others by admin: "rendre muet / muet"; local mute of a user or conversation: "mettre en sourdine / en sourdine"; media player: "couper le son" |
| deafen               | couper le son / son coupé       | admin: "rendre sourd / sourd"; undeafen = "réactiver le son"                                                                                            |
| friend               | ami                             |                                                                                                                                                         |
| friend request       | demande d’ami                   |                                                                                                                                                         |
| direct message       | message privé                   |                                                                                                                                                         |
| private message      | message privé                   |                                                                                                                                                         |
| message              | message                         |                                                                                                                                                         |
| edited               | modifié                         | the marker on an edited chat message, in brackets                                                                                                       |
| Message deleted      | Message supprimé                | placeholder left by a deleted chat message; never "unsent"                                                                                              |
| notification         | notification                    |                                                                                                                                                         |
| settings             | paramètres                      | Quick settings = "Paramètres rapides" (Windows FR); not "réglages"                                                                                      |
| profile              | profil                          |                                                                                                                                                         |
| avatar               | avatar                          |                                                                                                                                                         |
| badge                | badge                           |                                                                                                                                                         |
| overlay              | overlay                         | masculin; "overlay en jeu" as Discord/Steam FR                                                                                                          |
| join                 | rejoindre                       |                                                                                                                                                         |
| leave                | quitter                         |                                                                                                                                                         |
| connect              | se connecter / connecté         |                                                                                                                                                         |
| disconnect           | se déconnecter / déconnecté     |                                                                                                                                                         |
| certificate          | certificat                      |                                                                                                                                                         |
| ban                  | bannir / bannissement           |                                                                                                                                                         |
| kick                 | expulser                        |                                                                                                                                                         |
| move                 | déplacer                        |                                                                                                                                                         |
| comment              | commentaire                     |                                                                                                                                                         |
| nickname             | pseudo                          |                                                                                                                                                         |
| username             | nom d’utilisateur               |                                                                                                                                                         |
| register             | s’enregistrer / enregistré      |                                                                                                                                                         |
| admin                | administration / administrateur | menu label "Administration", role "administrateur"; not "Admin"                                                                                         |
| permission           | permission                      | as Discord FR; not "droit" and "autorisation"                                                                                                           |
| invite               | inviter / invitation            |                                                                                                                                                         |
| tray                 | zone de notification            | Windows FR                                                                                                                                              |
| pin                  | épingler / désépingler          |                                                                                                                                                         |
| ping                 | ping                            | network latency                                                                                                                                         |
| reaction             | réaction                        |                                                                                                                                                         |
| emoji                | emoji                           |                                                                                                                                                         |
| file                 | fichier                         |                                                                                                                                                         |
| upload               | envoyer / envoi                 | bandwidth: "débit montant"                                                                                                                              |
| stream               | flux                            |                                                                                                                                                         |
| viewer               | spectateur                      |                                                                                                                                                         |
| live                 | en direct                       |                                                                                                                                                         |
| chat                 | chat                            | as Twitch FR; not "discussion" in labels (unsure)                                                                                                       |
| mention              | mention / mentionner            |                                                                                                                                                         |
| activity             | activité                        |                                                                                                                                                         |
| follow               | suivre                          | Following = "Suivi"                                                                                                                                     |
| repository           | dépôt                           |                                                                                                                                                         |
| install              | installer / installation        |                                                                                                                                                         |
| update               | mettre à jour / mise à jour     |                                                                                                                                                         |
| volume               | volume                          |                                                                                                                                                         |
| microphone           | microphone                      | "micro" in short labels                                                                                                                                 |
| speaker              | haut-parleurs                   | audio device; person talking = "orateur" (priority speaker = "orateur prioritaire")                                                                     |
| headphones           | casque                          |                                                                                                                                                         |
| noise suppression    | suppression du bruit            | not "suppression de bruit"/"réduction de bruit"                                                                                                         |
| echo cancellation    | annulation d’écho               |                                                                                                                                                         |
| push to mute         | appuyer pour couper le micro    | (unsure)                                                                                                                                                |
| hotkey               | raccourci                       |                                                                                                                                                         |
| shortcut             | raccourci                       | "raccourci clavier" where needed                                                                                                                        |
| theme                | thème                           |                                                                                                                                                         |
| dark                 | sombre                          |                                                                                                                                                         |
| light                | clair                           | intensity level = "léger/légère"                                                                                                                        |
| tip                  | astuce                          |                                                                                                                                                         |
| wizard               | assistant de configuration      |                                                                                                                                                         |
| import               | importer                        |                                                                                                                                                         |
| link                 | lien                            |                                                                                                                                                         |
| relay                | relais                          | mumpeer relay; “diffusion par relais” for fan-out                                                                                                       |
| peer-to-peer         | pair à pair                     | no hyphens; “P2P” only in search terms                                                                                                                  |
| online / offline     | en ligne / hors ligne           |                                                                                                                                                         |
| Apps (menu/button)   | Applis                          | “menu Applis”                                                                                                                                           |
| Do Not Disturb       | Ne pas déranger                 | short badge “NPD” is invented (unsure)                                                                                                                  |
| favourite / favorite | favori                          |                                                                                                                                                         |

### Gaeilge (ga)

Register: informal singular "tú" (do, duit, ort), never plural "sibh"/"-igí". Buttons: 2nd person singular imperative (Ceangail, Sábháil, Téigh isteach), states as past participle (ceangailte, balbhaithe).

| English              | Irish                                         | Note                                                                                  |
| -------------------- | --------------------------------------------- | ------------------------------------------------------------------------------------- |
| channel              | cainéal                                       | pl. cainéil                                                                           |
| sub-channel          | fochainéal                                    | pl. fochainéil                                                                        |
| server               | freastalaí                                    | pl. freastalaithe                                                                     |
| server browser       | brabhsálaí freastalaithe                      |                                                                                       |
| screen share         | comhroinnt scáileáin                          |                                                                                       |
| share your screen    | Comhroinn do scáileán                         |                                                                                       |
| camera               | ceamara                                       |                                                                                       |
| watch party          | Breathnú le chéile                            | was "Féachaint le chéile"/"cóisir féachana" (unsure)                                  |
| watch (verb)         | breathnaigh; ag breathnú                      | issue #291: "Stop ag breathnú", not "Stop ag féachaint"                               |
| view (look at)       | Féach ar                                      | e.g. "Féach ar an bpróifíl"                                                           |
| player               | seinnteoir                                    |                                                                                       |
| playlist             | seinnliosta                                   | téarma.ie spelling; drop "seinmliosta"                                                |
| plugin               | breiseán                                      | pl. breiseáin                                                                         |
| stage                | ardán                                         | (unsure)                                                                              |
| whisper              | cogar; ag cogarnach                           | noun/permission "Cogar", not "Cogarnach"                                              |
| Push-to-talk         | Push-to-talk                                  | stays English (glossary); "eochair Push-to-talk"; drop "Brúigh-chun-cainte"           |
| push to mute         | brúigh chun balbhú                            | (unsure)                                                                              |
| voice activity       | gníomhaíocht ghutha                           | lenited genitive                                                                      |
| mute                 | Balbhaigh; balbhaithe                         |                                                                                       |
| deafen               | Bodhraigh; bodhraithe                         | undeafen: Díbhodhraigh                                                                |
| friend               | cara                                          | pl. cairde                                                                            |
| friend request       | iarratas cairdis                              |                                                                                       |
| direct message       | teachtaireacht dhíreach                       |                                                                                       |
| private message      | teachtaireacht phríobháideach                 |                                                                                       |
| message              | teachtaireacht                                |                                                                                       |
| edited               | curtha in eagar                               | the marker on an edited chat message, in brackets                                     |
| Message deleted      | Scriosadh an teachtaireacht                   | placeholder left by a deleted chat message; never "unsent"                            |
| notification         | fógra                                         | pl. fógraí                                                                            |
| settings             | socruithe                                     |                                                                                       |
| profile              | próifíl                                       |                                                                                       |
| avatar               | abhatár                                       |                                                                                       |
| badge                | suaitheantas                                  |                                                                                       |
| overlay              | forleagan                                     |                                                                                       |
| join                 | Téigh isteach                                 | not "Glac páirt"/"Dul isteach"; fix untranslated "Join"                               |
| leave                | Fág                                           |                                                                                       |
| connect              | Ceangail; ceangailte                          | past "cheangail" (fix "d’cheangail")                                                  |
| disconnect           | Dícheangail; dícheangailte                    | drop "dínasc", "dichasc"                                                              |
| certificate          | teastas                                       | drop "Deimhne"                                                                        |
| ban                  | Coisc (verb); cosc (noun)                     | pl. coscanna; drop "Toirmisc"                                                         |
| kick                 | Caith amach                                   | fix typo "Cait amach"; drop "Ciceáil"                                                 |
| move                 | Bog                                           |                                                                                       |
| comment              | trácht                                        | drop "nóta"/"tuairim" for the user comment                                            |
| nickname             | leasainm                                      |                                                                                       |
| username             | ainm úsáideora                                |                                                                                       |
| register             | Cláraigh; cláraithe                           |                                                                                       |
| admin                | riarachán (area); riarthóir (person)          |                                                                                       |
| permission           | cead                                          | pl. ceadanna                                                                          |
| invite               | cuireadh; Tabhair cuireadh                    | pl. cuirí                                                                             |
| tray                 | tráidire an chórais                           | short: tráidire                                                                       |
| pin                  | Pionnáil; pionnáilte                          | drop "greamaithe" (unsure)                                                            |
| reaction             | imoibriú                                      | (unsure)                                                                              |
| emoji                | emoji                                         |                                                                                       |
| file                 | comhad                                        |                                                                                       |
| upload               | uaslódáil                                     |                                                                                       |
| stream               | sruth                                         |                                                                                       |
| viewer               | breathnóir                                    | pl. breathnóirí; counts "{{count}} breathnóir"; image viewer = amharcóir              |
| live                 | Beo                                           | as on TG4 broadcasts                                                                  |
| chat                 | comhrá                                        |                                                                                       |
| mention              | lua; Luaigh                                   | pl. luanna                                                                            |
| activity             | gníomhaíocht                                  |                                                                                       |
| follow               | Lean; ag leanúint                             | unfollow: Stop ag leanúint (matches "Stop ag breathnú"); drop "Scoir de … a leanúint" |
| repository           | stór                                          |                                                                                       |
| install              | Suiteáil; suiteáilte                          |                                                                                       |
| update               | nuashonrú (noun); Nuashonraigh (verb)         |                                                                                       |
| volume               | airde fuaime                                  | drop "Kreath", "Toirt"                                                                |
| microphone           | micreafón                                     |                                                                                       |
| speaker              | callaire (device); cainteoir (person talking) |                                                                                       |
| headphones           | cluasáin                                      | drop "cluaisíní"                                                                      |
| noise suppression    | laghdú torainn                                | drop "cosc/ceapadh/cuimsiú torainn" (unsure)                                          |
| echo cancellation    | cealú macalla                                 |                                                                                       |
| hotkey               | aicearra                                      | same as shortcut                                                                      |
| shortcut             | aicearra                                      |                                                                                       |
| theme                | téama                                         |                                                                                       |
| dark                 | dorcha                                        |                                                                                       |
| light                | geal (theme); éadrom (strength)               | drop "Solas"                                                                          |
| tip                  | leid                                          | pl. leideanna                                                                         |
| wizard               | treoraí                                       | drop "draoi"                                                                          |
| import               | Iompórtáil                                    |                                                                                       |
| link                 | nasc; nasctha                                 |                                                                                       |
| favourite / favorite | ceanán                                        | pl. ceanáin                                                                           |
| preview              | réamhamharc                                   |                                                                                       |
| on / off (state)     | ar siúl / as                                  | not "múchta" for off                                                                  |
| stop                 | Stop                                          |                                                                                       |
| block (user)         | Bac; bactha                                   | unblock: Díbhac; also for technical blocks (UDP bactha); drop "blocáil/blocáilte"     |
| Apps (button)        | Aipeanna                                      | Apps menu: Roghchlár na nAipeanna; drop "feidhmchláir"                                |
| identity             | aitheantas                                    | drop "féiniúlacht", "céannacht"                                                       |
| connection           | ceangal                                       | pl. ceangail; "nasc" only for links                                                   |
| unlink               | Dínasc                                        | link/unlink only, not disconnect                                                      |
| dismiss              | Ruaig                                         | (unsure)                                                                              |
| nobody (option)      | Níl aon duine                                 | drop "Duine ar bith" (reads as "anyone") (unsure)                                     |
| low-latency mode     | mód moille ísle                               | drop "mód moill íseal"                                                                |
| peer-to-peer         | piar le piar                                  | (unsure)                                                                              |
| CPU                  | LAP                                           | (unsure)                                                                              |
| system keychain      | eochairfháinne an chórais                     | (unsure)                                                                              |
| extras (features)    | gnéithe breise                                | not "breiseáin" (= plugins)                                                           |
| typography           | ’ and “ ”                                     | curly apostrophe and quotes everywhere; ellipsis "…"                                  |

### हिन्दी (hi)

Hindi is written in Devanagari and follows the modern app Hindi of the large apps (Android, WhatsApp, Discord, YouTube): everyday words, with the English loanword in Devanagari where that is what people really say ("सर्वर", "चैनल", "सेटिंग्स"), not the formal Sanskrit-based coinage ("परिसेवक", "वाहिका").

- Register: the polite **आप** form in every file, never तुम or तू. This is the one exception to the informal rule above, because Hindi apps address the user with आप. Buttons and menu actions use the आप imperative ending in "-एं": "जुड़ें", "सेव करें", "हटाएं". States use "है"/"हैं" or a bare participle ("कनेक्ट है", "म्यूट है"); short labels and tabs are bare nouns ("सेटिंग्स", "दोस्त").
- Verbs from loanwords take "करें" ("म्यूट करें", "अपलोड करें", "इंस्टॉल करें"); the matching noun or state is the bare loanword ("म्यूट", "अपलोड").
- Spelling: write the nukta in loanwords (फ़ाइल, प्रोफ़ाइल, ज़ूम, यूज़र, वॉइस with ऑ). Write the nasal with the anusvara, as Android does ("करें", "जाएं", "हटाएं", "सूचनाएं"), never with the chandrabindu ("जाएँ"). Use these spellings everywhere; the table below is the reference.
- Latin script stays for: product and service names (Mumcord, Mumble, mumpeer, mumbot, YouTube, Spotify, Twitch, GitHub, Discord, TeamSpeak), Push-to-talk and PTT, the technical names and abbreviations in "Words that stay in English" (Opus, TLS, QUIC, P2P, SHA-256, RNNoise, VAD, Mumble Link, GIF, URL, ID, IP, OK, CPU, GPU), file names, paths, commands, codec names and units (ms, kbit/s, MB, px, Hz, dB, fps). "Beta" is written "बीटा".
- Digits: Latin digits (0–9) everywhere, never Devanagari digits (०–९). Dates, times and numbers that the app formats itself already come out with Latin digits.
- `{{placeholders}}` and `<0>…</0>` tags are copied exactly; only their position may move, and Hindi usually moves them (the verb goes to the end: "{{channel}} से जुड़ें"). Keyboard shortcuts and key names stay as in English (Ctrl+K, Shift, Enter, Esc, Tab, F8).
- Postpositions (ने, को, से, में, का/की/के, पर) are separate words after a placeholder or a Latin name: "{{name}} ने", "Mumcord में". Avoid wording whose gender depends on a placeholder: for a person use the honorific plural, which fits everyone ("{{name}} बोल रहे हैं", not "बोल रहा है"); for "का/की/के" pick by the Hindi noun that follows, not by the placeholder.
- Gender of loanwords, for agreement: चैनल, सर्वर, प्लगइन, मैसेज, कैमरा, माइक्रोफ़ोन, स्पीकर, लिंक, पासवर्ड are masculine; स्क्रीन, फ़ाइल, सेटिंग्स (plural), प्रोफ़ाइल, थीम, स्ट्रीम, चैट, सूचना are feminine.
- Plurals: Hindi has the `_one` and `_other` forms, the same keys as English. `_one` covers **0 and 1** ("0 मैसेज", "1 मैसेज"), `_other` everything from 2, so write `{{count}}` in both forms, never a fixed "1" or "एक". Masculine loanwords do not change in the plural ("{{count}} चैनल", "{{count}} सर्वर"); Hindi nouns do ("{{count}} सूचना" → "{{count}} सूचनाएं").
- Punctuation: a full sentence ends with the danda "।"; questions and exclamations keep "?" and "!". Buttons, labels and titles have no end mark. Ellipsis is "…", quotes are “ ”. No space before the danda.
- Names of tabs, buttons and menu entries inside a sentence are written exactly as their own label reads, in “ ” where the sentence would otherwise be unclear ("सेटिंग्स → प्राइवेसी", "“बदलाव करें” दबाएं"). Menu paths of the operating system stay in Latin as the English text has them ("System Settings → Privacy & Security → Local Network").

| English               | Hindi                  | Note                                                                                      |
| --------------------- | ---------------------- | ----------------------------------------------------------------------------------------- |
| channel               | चैनल                    | m.; plural unchanged                                                                      |
| sub-channel           | उप-चैनल                 |                                                                                           |
| server                | सर्वर                   | m.; "Mumble सर्वर"                                                                         |
| server browser        | सर्वर ब्राउज़र            |                                                                                           |
| screen share          | स्क्रीन शेयर              | noun; "स्क्रीन शेयरिंग" is not used                                                           |
| share your screen     | अपनी स्क्रीन शेयर करें      |                                                                                           |
| camera                | कैमरा                   |                                                                                           |
| watch party           | वॉच पार्टी              |                                                                                           |
| watch (verb)          | देखें                     |                                                                                           |
| player                | प्लेयर                   |                                                                                           |
| playlist              | प्लेलिस्ट                 |                                                                                           |
| plugin                | प्लगइन                  | m.; plural unchanged                                                                      |
| stage                 | स्टेज                    |                                                                                           |
| whisper               | व्हिस्पर                 | noun; verb "व्हिस्पर करें"                                                                    |
| Push-to-talk          | Push-to-talk           | Latin, as in every language; "Push-to-talk कुंजी"; PTT stays                                |
| voice activity        | वॉइस एक्टिविटी          |                                                                                           |
| mute                  | म्यूट करें                 | state "म्यूट है"; unmute "अनम्यूट करें"                                                          |
| deafen                | डेफ़न करें                 | state "डेफ़न है"; undeafen "अनडेफ़न करें"                                                        |
| friend                | दोस्त                   | plural unchanged; not "मित्र"                                                              |
| friend request        | फ़्रेंड रिक्वेस्ट             | f.                                                                                        |
| direct message        | डायरेक्ट मैसेज             |                                                                                           |
| private message       | निजी मैसेज               |                                                                                           |
| message               | मैसेज                    | m.; not "संदेश"                                                                             |
| edited                | बदला गया               | the marker on an edited chat message, in brackets                                         |
| Message deleted       | मैसेज हटाया गया          | placeholder left by a deleted chat message; never "unsent"                                |
| notification          | सूचना                   | f.; plural "सूचनाएं"                                                                        |
| settings              | सेटिंग्स                  | f. plural                                                                                 |
| profile               | प्रोफ़ाइल                | f.                                                                                        |
| avatar                | अवतार                  |                                                                                           |
| badge                 | बैज                     |                                                                                           |
| overlay               | ओवरले                   |                                                                                           |
| join                  | जुड़ें                     | "{{channel}} से जुड़ें"                                                                        |
| leave                 | छोड़ें                    |                                                                                           |
| connect               | कनेक्ट करें                | state "कनेक्ट है"; "कनेक्ट हो रहा है…"                                                          |
| disconnect            | डिस्कनेक्ट करें             | state "डिस्कनेक्ट है"                                                                         |
| connection            | कनेक्शन                  |                                                                                           |
| certificate           | सर्टिफ़िकेट               |                                                                                           |
| identity              | पहचान                  | f.                                                                                        |
| ban                   | बैन करें                  | noun "बैन"                                                                                 |
| kick                  | किक करें                 |                                                                                           |
| move                  | ले जाएं                  | "दूसरे चैनल में ले जाएं"                                                                         |
| comment               | टिप्पणी                 | f.                                                                                        |
| nickname              | निकनेम                  |                                                                                           |
| username              | यूज़रनेम                  |                                                                                           |
| user                  | यूज़र                    | not "उपयोगकर्ता"                                                                           |
| register              | रजिस्टर करें              | state "रजिस्टर्ड"                                                                           |
| admin                 | एडमिन                  |                                                                                           |
| permission            | अनुमति                  | f.; plural "अनुमतियां"                                                                      |
| invite                | इनवाइट करें              | noun "इनवाइट"                                                                             |
| tray                  | सिस्टम ट्रे               |                                                                                           |
| pin                   | पिन करें                 |                                                                                           |
| reaction              | रिएक्शन                 |                                                                                           |
| emoji                 | इमोजी                  |                                                                                           |
| file                  | फ़ाइल                   | f.; plural "फ़ाइलें"                                                                         |
| file sharing          | फ़ाइल शेयरिंग             |                                                                                           |
| upload                | अपलोड करें               | noun "अपलोड"                                                                              |
| download              | डाउनलोड करें             | noun "डाउनलोड"                                                                            |
| stream                | स्ट्रीम                  |                                                                                           |
| viewer                | दर्शक                   | plural unchanged                                                                          |
| live                  | लाइव                   | badge                                                                                     |
| chat                  | चैट                     |                                                                                           |
| voice                 | वॉइस                   | "वॉइस चैट", "वॉइस कनेक्शन"; "आवाज़" only for a person's own voice                             |
| relay                 | रिले                    |                                                                                           |
| online / offline      | ऑनलाइन / ऑफ़लाइन        |                                                                                           |
| mention               | मेंशन                    | verb "मेंशन करें"                                                                             |
| activity              | गतिविधि                | f.                                                                                        |
| follow                | फ़ॉलो करें                | stop: "फ़ॉलो करना बंद करें"                                                                   |
| repository            | रिपॉज़िटरी              | f.                                                                                        |
| install               | इंस्टॉल करें               | uninstall "अनइंस्टॉल करें"                                                                    |
| update                | अपडेट करें                | noun "अपडेट"                                                                               |
| volume                | वॉल्यूम                  |                                                                                           |
| microphone            | माइक्रोफ़ोन              | not the short "माइक"                                                                      |
| speaker               | स्पीकर                  | device; the person speaking is "बोलने वाला"                                                |
| headphones            | हेडफ़ोन                  |                                                                                           |
| noise suppression     | नॉइज़ सप्रेशन             |                                                                                           |
| echo cancellation     | इको कैंसिलेशन             |                                                                                           |
| push to mute          | Push-to-mute           | Latin, like Push-to-talk                                                                  |
| hotkey                | हॉटकी                  | f.                                                                                        |
| shortcut              | शॉर्टकट                 | key names stay Latin                                                                      |
| theme                 | थीम                    | f.                                                                                        |
| dark / light          | डार्क / लाइट            | theme names                                                                               |
| language              | भाषा                   |                                                                                           |
| tip                   | सुझाव                   |                                                                                           |
| wizard                | सेटअप विज़ार्ड            |                                                                                           |
| import                | इंपोर्ट करें               | noun "इंपोर्ट"                                                                              |
| link                  | लिंक                    | m.; link channels: "चैनल लिंक करें", unlink "अनलिंक करें"                                        |
| favourite / favorite  | पसंदीदा                 |                                                                                           |
| password              | पासवर्ड                 |                                                                                           |
| save                  | सेव करें                  |                                                                                           |
| cancel                | रद्द करें                 |                                                                                           |
| delete / remove       | हटाएं                   | one word for both                                                                         |
| close                 | बंद करें                  | also "turn off"; turn on is "चालू करें"                                                      |
| search                | खोजें                    | noun "खोज"                                                                                |
| error                 | गड़बड़ी                  | f.; not "त्रुटि"                                                                            |
| low-latency mode      | लो-लेटेंसी मोड            |                                                                                           |
| peer-to-peer          | पीयर-टू-पीयर            | abbreviation P2P stays Latin                                                              |
| privacy               | प्राइवेसी                | f.; not "निजता" or "गोपनीयता"; "private" is "निजी"                                        |
| official / unofficial | आधिकारिक / गैर-आधिकारिक | not "ऑफ़िशियल"                                                                             |
| edit                  | में बदलाव करें             | "चैनल में बदलाव करें"; bare button "बदलाव करें"; "बदलें" is "change"                               |
| change                | बदलें                    |                                                                                           |
| dismiss               | खारिज करें               | a notice, error or toast                                                                  |
| discard               | बदलाव छोड़ें              | unsaved changes; not "खारिज करें"                                                           |
| quit                  | बाहर निकलें              | "Mumcord से बाहर निकलें"; not "बंद करें" (close)                                                |
| try again / retry     | फिर से कोशिश करें         | not "दोबारा" or "फिर कोशिश करें"                                                            |
| reconnect             | फिर से कनेक्ट करें          |                                                                                           |
| restart               | रीस्टार्ट करें             | resume is "फिर से शुरू करें"                                                                   |
| encoder / encode      | एन्कोडर / एन्कोडिंग       | with the half न; decoder "डिकोडर"                                                         |
| media area            | मीडिया एरिया           | the English text never says "stage"; "स्टेज" is kept for that word                          |
| Do Not Disturb        | परेशान न करें             | bare as a label or title; in “ ” inside a sentence                                        |
| image / picture       | इमेज                    | f.; a file or profile picture; "तस्वीर" only for the video picture a camera or share sends |
| sound                 | साउंड                   | m.; "आवाज़" only for a person's voice                                                      |
| details               | जानकारी                | not "विवरण"                                                                               |
| status                | स्थिति                  | f.; "स्टेटस" only for the now-playing and now-gaming status                                 |
| content               | कॉन्टेंट                  | not "कंटेंट"                                                                                 |
| automatic             | अपने-आप                 | with the hyphen; the option name "Auto" is "ऑटो"                                          |
| group                 | ग्रुप                    | not "समूह"                                                                                 |
| member                | सदस्य                   |                                                                                           |
| clear                 | मिटाएं                  | history; a cache is "साफ़ करें", a field "हटाएं"                                              |
| direct (connection)   | सीधा                   | "सीधा कनेक्शन"; only "direct message" is "डायरेक्ट मैसेज"                                       |
| arrow keys            | ऐरो कुंजियां              |                                                                                           |
| key                   | कुंजी                    | f.                                                                                        |
| risk                  | जोखिम                  |                                                                                           |
| trust                 | भरोसा                  |                                                                                           |
| points (score)        | पॉइंट                   | not "अंक"                                                                                  |
| got it                | समझ गए                 |                                                                                           |
| what's new            | नया क्या है              | changelog is "चेंजलॉग"                                                                      |
| pop out               | अलग विंडो में खोलें         |                                                                                           |

### Hrvatski (hr)

Register: informal "ti" everywhere (tvoj, možeš, odaberi, koristi); never formal "Vi" (vaš, možete, odaberite, koristite). Buttons: 2nd person singular imperative ("Spremi", "Pridruži se", "Poveži se"); permission names and status labels use verbal nouns ("Šaptanje", "Izbacivanje").

| English                               | Croatian                                               | Note                                                                                                                                                   |
| ------------------------------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| channel                               | kanal                                                  |                                                                                                                                                        |
| sub-channel                           | podkanal                                               |                                                                                                                                                        |
| server                                | poslužitelj                                            |                                                                                                                                                        |
| server browser                        | preglednik poslužitelja                                |                                                                                                                                                        |
| screen share                          | dijeljenje zaslona                                     | always "zaslon", never "ekran"                                                                                                                         |
| share your screen                     | Podijeli zaslon                                        |                                                                                                                                                        |
| camera                                | kamera                                                 |                                                                                                                                                        |
| watch party                           | zajedničko gledanje                                    |                                                                                                                                                        |
| player                                | reproduktor                                            | not "player"; "mini reproduktor" (unsure)                                                                                                              |
| playlist                              | popis za reprodukciju                                  | short tab label "Popis" allowed; not "Playlista"                                                                                                       |
| plugin                                | dodatak                                                |                                                                                                                                                        |
| stage                                 | medijsko područje                                      | (unsure)                                                                                                                                               |
| whisper                               | šapat (noun), šaptanje (permission), šapni (button)    |                                                                                                                                                        |
| Push-to-talk                          | Push-to-talk                                           | stays English per glossary; not "Pritisni za govor"; "tipka Push-to-talk"                                                                              |
| voice activity                        | glasovna aktivnost                                     |                                                                                                                                                        |
| mute                                  | Isključi mikrofon (self) / Utišaj (others)             | state: "mikrofon isključen" / "utišan"                                                                                                                 |
| deafen                                | Isključi zvuk                                          | state: "zvuk isključen"; server: "Isključi zvuk na poslužitelju", not "Zagluši"                                                                        |
| friend                                | prijatelj                                              |                                                                                                                                                        |
| friend request                        | zahtjev za prijateljstvo                               |                                                                                                                                                        |
| direct message                        | izravna poruka                                         |                                                                                                                                                        |
| private message                       | privatna poruka                                        |                                                                                                                                                        |
| message                               | poruka                                                 |                                                                                                                                                        |
| edited                                | uređeno                                                | the marker on an edited chat message, in brackets                                                                                                      |
| Message deleted                       | Poruka je izbrisana                                    | placeholder left by a deleted chat message; never "unsent"                                                                                             |
| notification                          | obavijest                                              |                                                                                                                                                        |
| settings                              | postavke                                               |                                                                                                                                                        |
| profile                               | profil                                                 |                                                                                                                                                        |
| avatar                                | avatar                                                 |                                                                                                                                                        |
| badge                                 | značka                                                 | "Beta" badge: "oznaka Beta" acceptable                                                                                                                 |
| overlay                               | overlay (u igri)                                       | loanword common in Croatian gaming (unsure)                                                                                                            |
| join                                  | Pridruži se                                            | permission name "Ulazak"                                                                                                                               |
| leave                                 | Napusti                                                | "Izađi iz" only for views (full screen, large view)                                                                                                    |
| connect                               | Poveži se                                              | state "povezan"                                                                                                                                        |
| disconnect                            | Prekini vezu                                           | not "Odspoji se"; state "nije povezan"                                                                                                                 |
| certificate                           | certifikat                                             |                                                                                                                                                        |
| ban                                   | Zabrani (verb), zabrana (noun)                         | not "Banaj", "Banovi" → "Zabrane"                                                                                                                      |
| kick                                  | Izbaci                                                 |                                                                                                                                                        |
| move                                  | Premjesti                                              |                                                                                                                                                        |
| comment                               | komentar                                               |                                                                                                                                                        |
| nickname                              | nadimak                                                |                                                                                                                                                        |
| username                              | korisničko ime                                         |                                                                                                                                                        |
| register                              | Registriraj se                                         | state "registriran"                                                                                                                                    |
| admin                                 | administrator / Administracija (menu)                  | not bare "Admin"                                                                                                                                       |
| permission                            | dopuštenje                                             | Android/Windows hr; not "dozvola"                                                                                                                      |
| invite                                | pozivnica (noun), Pozovi (verb)                        |                                                                                                                                                        |
| tray                                  | područje obavijesti                                    | Windows hr term; "programska traka" is the taskbar (unsure)                                                                                            |
| pin                                   | Prikvači                                               | "Ping" stays "ping"                                                                                                                                    |
| reaction                              | reakcija                                               |                                                                                                                                                        |
| emoji                                 | emoji                                                  |                                                                                                                                                        |
| file                                  | datoteka                                               |                                                                                                                                                        |
| upload                                | slanje                                                 | not "upload"; "Ograničenje slanja"                                                                                                                     |
| stream                                | prijenos                                               | fix "struja" (electric current)                                                                                                                        |
| viewer                                | gledatelj                                              | image viewer: "preglednik slika"                                                                                                                       |
| live                                  | uživo                                                  |                                                                                                                                                        |
| chat                                  | chat                                                   | established loanword                                                                                                                                   |
| mention                               | spominjanje                                            |                                                                                                                                                        |
| activity                              | aktivnost                                              |                                                                                                                                                        |
| follow                                | Prati                                                  |                                                                                                                                                        |
| repository                            | repozitorij                                            |                                                                                                                                                        |
| install                               | Instaliraj                                             | noun "instalacija"                                                                                                                                     |
| update                                | Ažuriraj                                               | noun "ažuriranje"                                                                                                                                      |
| volume                                | glasnoća                                               |                                                                                                                                                        |
| microphone                            | mikrofon                                               |                                                                                                                                                        |
| speaker                               | zvučnik (device), govornik (person)                    |                                                                                                                                                        |
| headphones                            | slušalice                                              |                                                                                                                                                        |
| noise suppression                     | potiskivanje šuma                                      | not "suzbijanje šuma", "smanjenje buke"                                                                                                                |
| echo cancellation                     | poništavanje jeke                                      |                                                                                                                                                        |
| push to mute                          | pritisni za isključivanje mikrofona                    | (unsure)                                                                                                                                               |
| hotkey                                | prečac                                                 |                                                                                                                                                        |
| shortcut                              | prečac                                                 | "tipkovni prečac" when needed                                                                                                                          |
| favourite / favorite                  | omiljeno; Dodaj u omiljene                             | not "favorit"                                                                                                                                          |
| options                               | mogućnosti                                             | not "opcije" (Microsoft hr); Steam: "Mogućnosti pokretanja na Steamu" (Steam has no hr UI)                                                             |
| reset                                 | Vrati na zadano (settings) / Poništi (avatar, comment) | not "resetiraj"                                                                                                                                        |
| full screen                           | cijeli zaslon                                          | not "cijeli ekran"                                                                                                                                     |
| past-tense actor (started, invited …) | pokrenuo/la, pozvao/la                                 | "/la" everywhere, also 2nd person ("Prestao/la si", "Jesi li mislio/la") (unsure)                                                                      |
| you are connected / not connected     | Povezan/a si, Nisi povezan/a                           | adjectives about "ti" and {{name}} announcements take "/a"; short status labels about others ("utišan", "Registriran") stay masculine generic (unsure) |
| relay                                 | relej                                                  | "bot releja", "Relej poslužitelja {{server}}"                                                                                                          |
| online / offline                      | na mreži / izvan mreže                                 | label "Izvan mreže"; in sentences "nije na mreži" is fine                                                                                              |
| end-to-end encrypted                  | sveobuhvatno šifrirano                                 | WhatsApp hr wording (unsure)                                                                                                                           |
| transport (UDP/TCP)                   | protokol                                               | "prijenos" is reserved for stream (unsure)                                                                                                             |
| quotation marks                       | „…“                                                    | low-high Croatian quotes everywhere, never "…" or „…”                                                                                                  |
| menu path after "u"                   | u odjeljku Postavke → …                                | keeps the menu name in the nominative                                                                                                                  |

### Magyar (hu)

Register: informal "te" everywhere (tegező imperative: "Válaszd", "Használj"); never "Ön/Önt", formal "-jon/-jen" imperatives or "Kérjük". Typography: quotes „…”, spaced en dash " – ", ellipsis "…". Buttons: noun of action ("Csatlakozás", "Mentés", "Telepítés"), as Windows/Android HU do; prompts/questions use 2nd person singular ("Kirúgod {{name}} felhasználót?").

| English                 | Hungarian           | Note                                                                                  |
| ----------------------- | ------------------- | ------------------------------------------------------------------------------------- |
| channel                 | csatorna            |                                                                                       |
| sub-channel             | alcsatorna          |                                                                                       |
| server                  | szerver             | not "kiszolgáló"                                                                      |
| server browser          | szerverböngésző     |                                                                                       |
| screen share            | képernyőmegosztás   |                                                                                       |
| share your screen       | Képernyő megosztása | button/title                                                                          |
| camera                  | kamera              |                                                                                       |
| watch party             | közös nézés         |                                                                                       |
| player                  | lejátszó            |                                                                                       |
| playlist                | lejátszási lista    |                                                                                       |
| plugin                  | bővítmény           |                                                                                       |
| stage                   | színpad             | (unsure)                                                                              |
| whisper                 | suttogás            | verb "suttog"; not "súgás" (= prompting)                                              |
| Push-to-talk            | Push-to-talk        | stays English; capital only at label start, lowercase mid-sentence ("a push-to-talk") |
| voice activity          | hangaktiválás       | VAD mode                                                                              |
| mute                    | némítás             | state "némítva"                                                                       |
| deafen                  | süketítés           | state "süketítve"; undeafen "süketítés feloldása"                                     |
| friend                  | barát               |                                                                                       |
| friend request          | barátkérelem        |                                                                                       |
| direct message          | közvetlen üzenet    |                                                                                       |
| private message         | privát üzenet       |                                                                                       |
| message                 | üzenet              |                                                                                       |
| edited                  | szerkesztve         | the marker on an edited chat message, in brackets                                     |
| Message deleted         | Üzenet törölve      | placeholder left by a deleted chat message; never "unsent"                            |
| notification            | értesítés           |                                                                                       |
| settings                | beállítások         |                                                                                       |
| profile                 | profil              |                                                                                       |
| avatar                  | avatar              | not "profilkép"                                                                       |
| badge                   | jelvény             |                                                                                       |
| overlay                 | overlay             | gamer loanword; "játékon belüli overlay" (unsure)                                     |
| join                    | csatlakozás         | channel entry permission may stay "Belépés"                                           |
| leave                   | kilépés             |                                                                                       |
| connect                 | csatlakozás         | state "csatlakozva"                                                                   |
| disconnect              | lecsatlakozás       | state "lecsatlakozva"; not "lekapcsolódás"                                            |
| certificate             | tanúsítvány         |                                                                                       |
| ban                     | kitiltás            |                                                                                       |
| kick                    | kirúgás             |                                                                                       |
| move                    | áthelyezés          |                                                                                       |
| comment                 | megjegyzés          | not "bemutatkozás"                                                                    |
| nickname                | becenév             |                                                                                       |
| username                | felhasználónév      |                                                                                       |
| register                | regisztráció        | verb "regisztrál"                                                                     |
| admin                   | admin               | "adminisztráció" for the section                                                      |
| permission (plugin)     | engedély            | as Android app permissions                                                            |
| permission (server ACL) | jogosultság         | Mumble channel rights                                                                 |
| invite                  | meghívás            | the thing sent: "meghívó"                                                             |
| tray                    | rendszertálca       | "tálca" alone = taskbar (unsure)                                                      |
| pin                     | kitűzés             | state "kitűzve"                                                                       |
| reaction                | reakció             |                                                                                       |
| emoji                   | emoji               |                                                                                       |
| file                    | fájl                |                                                                                       |
| upload                  | feltöltés           |                                                                                       |
| stream                  | közvetítés          | not "folyam"                                                                          |
| viewer                  | néző                | image viewer: "képnézegető"                                                           |
| live                    | élő                 | badge "ÉLŐ"/"Élő"                                                                     |
| chat                    | csevegés            | not "chat"; compounds "csevegőüzenet", "csevegési előzmények"                         |
| mention                 | említés             |                                                                                       |
| activity                | tevékenység         | not "aktivitás"                                                                       |
| follow                  | követés             |                                                                                       |
| repository              | tároló              |                                                                                       |
| install                 | telepítés           |                                                                                       |
| update                  | frissítés           |                                                                                       |
| volume                  | hangerő             |                                                                                       |
| microphone              | mikrofon            |                                                                                       |
| speaker                 | hangszóró           | person talking: "beszélő"                                                             |
| headphones              | fejhallgató         |                                                                                       |
| noise suppression       | zajszűrés           |                                                                                       |
| echo cancellation       | visszhangszűrés     |                                                                                       |
| push to mute            | Push-to-mute        | kept like Push-to-talk (unsure)                                                       |
| hotkey                  | gyorsbillentyű      |                                                                                       |
| shortcut                | gyorsbillentyű      | "billentyűparancsok" only for the keyboard help list                                  |
| theme                   | téma                |                                                                                       |
| dark                    | sötét               |                                                                                       |
| light                   | világos             | theme; intensity "enyhe"                                                              |
| tip                     | tipp                |                                                                                       |
| wizard                  | varázsló            |                                                                                       |
| import                  | importálás          |                                                                                       |
| audio                   | hang                | adjective "hang-"; avoid "audió"                                                      |
| relay                   | átjátszó            | mumpeer relay; not "továbbító"/"relé" (unsure)                                        |
| identity                | identitás           | client certificate identity (unsure)                                                  |
| link                    | link                | "linkelőnézet" for link preview; not "hivatkozás"                                     |
| Beta                    | Beta                | Latin spelling per glossary, not "Béta" (unsure)                                      |
| data saver              | Adatkímélő          | camera quality option                                                                 |
| fps                     | fps                 | not "kép/s"                                                                           |
| positional audio        | térhatású hang      | (unsure)                                                                              |

### Íslenska (is)

Icelandic follows the wording of the Icelandic localisations of Windows, Android and Firefox: native words over loanwords ("netþjónn", not "server"; "viðbót", not "plugin"), as Icelandic language policy expects.

- Register: informal **þú/þig/þér/þín** everywhere, as in every Icelandic app; never "þér" as a polite plural. Buttons and menu entries are infinitives without "að" ("Vista", "Ganga í", "Hætta við"), as Windows and Android do; instructions in sentences are imperatives ("Sláðu inn", "Veldu", "Reyndu aftur").
- Gender: Icelandic adjectives and participles agree with "þú". Where a word describes the user, write both forms, the feminine first with the masculine ending in brackets ("tengd(ur)", "búin(n)", "Velkomin(n)"); where brackets do not work, use a slash ("bönnuð/bannaður", "sjálfa(n) þig"). For other people use the neutral "viðkomandi" or "manneskja" (f.) instead of "hann"/"hún".
- Declension: product and service names are not declined (Mumcord, Mumble, YouTube); build the case with a word before them or a hyphenated compound ("Mumcord-notandi", "YouTube-tengill", "í Mumcord"). Placeholders stay undeclined; avoid wording that needs the genitive of `{{name}}` where possible, or put the noun first ("skjádeiling {{name}}", "myndavél {{name}}").
- Keep the letters þ, ð, æ, ö, á, é, í, ó, ú, ý exactly; never replace them with th, d, ae or o.
- Plurals: `_one` and `_other`, like English, but `_one` covers every number ending in 1 except 11 (1, 21, 31, 101 …) and `_other` everything else, including 0 and 11. Write `{{count}}` in both forms, never a fixed "1" or "einn". Where the `_one` key has no `{{count}}` (a list of names), use wording that fits one or many ("{{names}}: kveikt á myndavél").
- Numbers: decimal comma ("3,9 GB") and a full stop as thousands separator ("2.000"). Units stay as in English (ms, kbit/s, MB); "fps" is "rammar/s".
- Punctuation: quotes are „…“ (low-high), never straight "…". Ellipsis is "…". Time is written "kl. {{time}}".
- Latin technical names stay as listed in "Words that stay in English"; "Beta" stays "Beta". Permission names of the Mumble ACL inside sentences stay in English where the server uses them as names ("Ban-réttinn", "Register-réttinn").

| English              | Icelandic                                      | Note                                             |
| -------------------- | ---------------------------------------------- | ------------------------------------------------ |
| channel              | rás (f., pl. rásir)                            |                                                  |
| sub-channel          | undirrás                                       | parent channel: "yfirrás"                        |
| root channel         | rótarrás; "Root-rásin" where the name is meant |                                                  |
| server               | netþjónn (pl. netþjónar)                       | not "þjónn", not "server"                        |
| server browser       | listi yfir opinbera netþjóna                   |                                                  |
| screen share         | skjádeiling                                    |                                                  |
| share your screen    | deila skjánum þínum                            |                                                  |
| camera               | myndavél                                       |                                                  |
| watch party          | sameiginlegt áhorf                             | (unsure)                                         |
| player               | spilari                                        |                                                  |
| playlist             | spilunarlisti                                  |                                                  |
| plugin               | viðbót (f., pl. viðbætur)                      | referred to as "hún"                             |
| stage                | svið                                           |                                                  |
| whisper / shout      | hvísla, hvísl / kalla, kall                    |                                                  |
| Push-to-talk         | Push-to-talk                                   | stays English; "Push-to-talk-lykill"             |
| voice activation     | raddvirkjun                                    | voice activity: "raddvirkni"                     |
| mute (self)          | þagga / afþagga                                | state "þaggaður"; microphone off: "hljóðnemi af" |
| deafen               | hljóð af / hljóð á; "loka á hljóð" for others  | (unsure)                                         |
| friend               | vinur (pl. vinir)                              |                                                  |
| private message      | einkaskilaboð                                  | "skilaboð" is plural-only (n.)                   |
| message              | skilaboð                                       |                                                  |
| message request      | skilaboðabeiðni                                | chat request: "spjallbeiðni"                     |
| edited               | (breytt)                                       | marker on an edited message                      |
| Message deleted      | Skilaboðum eytt                                |                                                  |
| notification         | tilkynning                                     |                                                  |
| Do Not Disturb       | Ekki trufla                                    | as Windows and Android is                        |
| settings             | stillingar                                     |                                                  |
| profile              | notandasnið                                    | profile card: "notandaspjald"                    |
| avatar               | notandamynd                                    |                                                  |
| badge                | merki                                          |                                                  |
| overlay              | yfirlag                                        | in-game overlay: "yfirlag í leikjum" (unsure)    |
| join                 | ganga í                                        | "Ganga í rás"                                    |
| leave                | fara úr / yfirgefa                             |                                                  |
| connect / disconnect | tengjast / aftengjast; tengt / aftengt         |                                                  |
| certificate          | skilríki (n., same in sg. and pl.)             | client certificate: "biðlaraskilríki"            |
| identity             | auðkenni                                       |                                                  |
| client               | biðlari                                        |                                                  |
| ban / unban          | banna, bann / aflétta banni                    |                                                  |
| kick                 | sparka út                                      |                                                  |
| block                | útiloka / útilokun                             |                                                  |
| move                 | færa                                           |                                                  |
| comment              | athugasemd                                     |                                                  |
| username             | notandanafn                                    |                                                  |
| register             | skrá / skráning                                | unregister: "afskrá"                             |
| admin                | stjórnandi                                     |                                                  |
| permission           | heimild                                        | a Mumble right in sentences: "réttur"            |
| invite               | boð                                            |                                                  |
| tray                 | kerfisbakki                                    |                                                  |
| pin                  | festa / losa                                   | pin a version: "festa útgáfu"                    |
| reaction             | viðbragð                                       |                                                  |
| file                 | skrá                                           |                                                  |
| upload / download    | upphleðsla, senda upp / niðurhal, sækja        |                                                  |
| stream               | streymi                                        |                                                  |
| viewer               | áhorfandi (pl. áhorfendur)                     | image viewer: "myndskoðari"                      |
| live                 | í beinni                                       | the badge: "Í beinni"                            |
| chat                 | spjall                                         |                                                  |
| mention              | minnast á / tilvísun                           |                                                  |
| activity             | virkni                                         |                                                  |
| follow               | fylgja                                         |                                                  |
| repository           | safn                                           |                                                  |
| install              | setja upp / uppsetning                         |                                                  |
| update               | uppfæra / uppfærsla                            |                                                  |
| volume               | hljóðstyrkur                                   |                                                  |
| microphone           | hljóðnemi                                      |                                                  |
| speaker              | hátalari (device); ræðumaður (person)          | priority speaker: "forgangsræðumaður"            |
| headphones           | heyrnartól                                     |                                                  |
| noise suppression    | suðdeyfing                                     |                                                  |
| echo cancellation    | bergmálsdeyfing                                |                                                  |
| hotkey / shortcut    | flýtilykill                                    | global: "altækur flýtilykill"                    |
| relay                | endurvarpi (m.)                                | relay bot: "endurvarpsþjarkur" (unsure)          |
| direct (connection)  | beint / bein tenging                           |                                                  |
| peer-to-peer         | jafningi til jafningja; jafningjatenging       |                                                  |
| bot                  | þjarkur                                        |                                                  |
| encoder / codec      | kóðari                                         |                                                  |
| low-latency mode     | lítil töf                                      |                                                  |
| setup (wizard)       | uppsetning / uppsetningarleiðsögn              |                                                  |
| Auto (option)        | Sjálfvirkt                                     |                                                  |
| log                  | atvikaskrá                                     |                                                  |
| crash report         | hrunskýrsla                                    |                                                  |
| security score       | öryggiseinkunn                                 | high risk: "mikil áhætta", "áhættusöm"           |
| quotes               | „…“                                            |                                                  |

### Italiano (it)

Register: informal "tu" everywhere (Sei, Puoi, Il tuo …); no "Lei", and no impersonal "si" where English says "you" (e.g. "si possono disattivare" → "puoi disattivare"). Typography: quotes « », straight apostrophe ', "…" without a space before it. Buttons: imperative 2nd person singular ("Entra", "Salva", "Connetti"); infinitive only for permission names and in confirm-dialog questions ("Reimpostare l'avatar?").

| English                   | Italian                                                 | Note                                                                            |
| ------------------------- | ------------------------------------------------------- | ------------------------------------------------------------------------------- |
| channel                   | canale                                                  |                                                                                 |
| sub-channel               | sottocanale                                             |                                                                                 |
| server                    | server                                                  | invariable plural                                                               |
| server browser            | elenco dei server                                       | native review: kept                                                             |
| screen share              | condivisione schermo                                    |                                                                                 |
| share your screen         | Condividi lo schermo                                    | not "il tuo schermo"                                                            |
| camera                    | fotocamera                                              | webcam; as Windows, Teams, Meet (native review: kept, not "videocamera")        |
| watch party               | visione di gruppo (f.)                                  | "Esci dalla visione di gruppo"; was "watch party" (native review)               |
| player                    | lettore                                                 | was mostly "player"; "Mini lettore"                                             |
| playlist                  | playlist (f.)                                           |                                                                                 |
| plugin                    | plugin                                                  | invariable plural                                                               |
| stage                     | palco                                                   | native review: kept                                                             |
| whisper                   | sussurrare / Sussurra                                   | permission name "Sussurrare"                                                    |
| Push-to-talk              | Push-to-talk                                            | "tasto Push-to-talk"                                                            |
| voice activity            | attività vocale                                         |                                                                                 |
| mute                      | Disattiva microfono (self) · Silenzia (others)          | state: "Microfono disattivato" / "Silenziato"; media players: "Disattiva audio" |
| deafen                    | Disattiva audio                                         | state "Audio disattivato"; "Disattiva audio sul server", not "Assorda"          |
| friend                    | amico                                                   |                                                                                 |
| friend request            | richiesta di amicizia                                   |                                                                                 |
| direct message            | messaggio diretto                                       |                                                                                 |
| private message           | messaggio privato                                       |                                                                                 |
| message                   | messaggio                                               |                                                                                 |
| edited                    | modificato                                              | the marker on an edited chat message, in brackets                               |
| Message deleted           | Messaggio eliminato                                     | placeholder left by a deleted chat message; never "unsent"                      |
| notification              | notifica                                                |                                                                                 |
| settings                  | impostazioni                                            |                                                                                 |
| profile                   | profilo                                                 |                                                                                 |
| avatar                    | avatar                                                  |                                                                                 |
| badge                     | badge                                                   | not "Distintivo"                                                                |
| overlay                   | overlay                                                 | "Overlay in gioco", not "nel gioco"                                             |
| join                      | Entra / entrare                                         | not "Unisciti"                                                                  |
| leave                     | Esci (da)                                               | "Leave voice" → "Esci dal canale vocale"                                        |
| connect                   | Connetti / connesso                                     |                                                                                 |
| disconnect                | Disconnetti / disconnesso                               |                                                                                 |
| certificate               | certificato                                             |                                                                                 |
| ban                       | Bandisci / ban (noun)                                   | permission name "Bandire", not "Bannare"                                        |
| kick                      | Espelli / espulsione                                    |                                                                                 |
| move                      | Sposta                                                  |                                                                                 |
| comment                   | commento                                                |                                                                                 |
| nickname                  | nickname                                                | as Discord (native review: kept)                                                |
| username                  | nome utente                                             |                                                                                 |
| register                  | Registrati (self) / registrato                          |                                                                                 |
| admin                     | amministrazione (area) / amministratore (role)          | not "Admin" menu label                                                          |
| permission                | permesso                                                | not plugin "autorizzazione"                                                     |
| invite                    | invito / Invita                                         |                                                                                 |
| tray                      | area di notifica                                        |                                                                                 |
| pin                       | Fissa / fissato                                         | unpin "Non fissare più"; pinned plugin version "Fissa la versione"              |
| reaction                  | reazione                                                |                                                                                 |
| emoji                     | emoji                                                   |                                                                                 |
| file                      | file                                                    |                                                                                 |
| upload                    | upload (bandwidth) / Carica (action)                    |                                                                                 |
| stream                    | trasmissione                                            | was "flusso" (native review: kept)                                              |
| viewer                    | spettatore                                              | image viewer: "visualizzatore"                                                  |
| live                      | In diretta                                              | was "Live"                                                                      |
| chat                      | chat                                                    |                                                                                 |
| mention                   | menzione / menziona                                     |                                                                                 |
| activity                  | attività                                                |                                                                                 |
| follow                    | Segui / Stai seguendo                                   | not "Seguito" for "Following"                                                   |
| repository                | repository                                              |                                                                                 |
| install                   | Installa                                                |                                                                                 |
| update                    | Aggiorna / aggiornamento                                |                                                                                 |
| volume                    | volume                                                  |                                                                                 |
| microphone                | microfono                                               |                                                                                 |
| speaker                   | altoparlanti (device) / oratore (person)                |                                                                                 |
| headphones                | cuffie                                                  |                                                                                 |
| noise suppression         | soppressione del rumore                                 | not "riduzione del rumore" (as Discord)                                         |
| echo cancellation         | cancellazione dell'eco                                  |                                                                                 |
| push to mute              | Push-to-mute                                            | analogous to Push-to-talk (native review: kept)                                 |
| hotkey                    | scorciatoia                                             |                                                                                 |
| shortcut                  | scorciatoia (da tastiera)                               |                                                                                 |
| theme                     | tema                                                    |                                                                                 |
| dark                      | scuro                                                   |                                                                                 |
| light                     | chiaro (theme) / leggero (strength)                     |                                                                                 |
| tip                       | suggerimento                                            |                                                                                 |
| wizard                    | procedura guidata                                       |                                                                                 |
| import                    | Importa                                                 |                                                                                 |
| link                      | link (URL) / collegamento (linked channels)             |                                                                                 |
| favourite / favorite      | preferito / preferiti                                   |                                                                                 |
| loading                   | Caricamento…                                            |                                                                                 |
| relay                     | relay (m.)                                              | "il relay", kept in English (native review: kept)                               |
| mirror                    | mirror (m.)                                             | kept in English (native review: kept)                                           |
| unload (developer plugin) | Rimuovi                                                 | not "Scarica" (= download) (native review: kept)                                |
| crash report              | rapporto di crash (file) / segnalazione di crash (sent) | was "arresto anomalo" (native review)                                           |
| graphics card             | scheda grafica                                          | not "scheda video"                                                              |
| frame rate                | frequenza fotogrammi                                    | not "fotogrammi/s"; unit "fps"                                                  |
| Auto (option name)        | Automatico / Automatica                                 | quoted as «Automatico» in hints, not "Auto"                                     |
| activity row label        | "{{action}}: <thing> ({{name}})"                        | selfName "tu"                                                                   |

Plural forms: Italian has `_one`, `_many` and `_other`. `_many` covers numbers like 1 000 000, which need "di" before a noun ("{{count}} di persone"), but not before an adjective or verb ("{{count}} saltati", "{{count}} stanno guardando").

### 日本語 (ja)

Japanese follows the UI Japanese of the large apps (Windows, macOS, Android, Discord, Firefox): katakana for the established loanwords ("サーバー", "チャンネル", "プラグイン"), kanji words where they are the normal software term ("設定", "接続", "削除"), and no invented or literary words.

- Register: polite です/ます in every full sentence (hints, explanations, errors, confirmations), never plain だ/である. This is the second exception to the informal rule above, because Japanese software addresses the user politely. Avoid over-honorific forms (いただけます, ございます); "もう一度お試しください" is the one fixed polite phrase for "please try again".
- Buttons, menu entries, tabs and labels are short noun phrases or the plain verb stem, as in Japanese software: "保存", "キャンセル", "参加", "削除", "プロフィールを編集", "カメラをオンにする". Never です/ます on a button. Titles that ask something end in "？" ("削除しますか？").
- "You" (あなた) is used only where the sentence needs it to be clear ("あなたのIPアドレス", "あなたへのメンション"); otherwise it is left out, as Japanese does. The user's own things are "自分の…" in labels ("自分のチャンネル", "自分のステータス").
- No honorific after other people's names: "{{name}}が参加しました", not "{{name}}さん". Only the wizard's greeting to the user themself uses "さん".
- Script and spacing: no space between Japanese and Latin words or placeholders ("Mumcordを開く", "{{name}}が参加しました"). Numbers with units keep the space the English has before Latin units ("10 ms", "2 GB", "30 fps"); Japanese counters follow the number directly ("3人", "5件", "10秒").
- Long vowel mark: write the final "ー" as Microsoft does: サーバー, フォルダー, ユーザー, プレーヤー, ブラウザー, コンピューター, エンコーダー, マネージャー.
- Punctuation: full-width "、" and "。" in sentences; full-width "（ ）", "：" and "？" / "！" next to Japanese text; quotes and names of buttons, tabs and settings in 「 」 ("「設定 → プライバシー」で変更できます"). Keep "·", "/", "→", "–" and ASCII symbols that are part of a pattern ("{{used}} / {{max}}"). Ellipsis is "…".
- Latin script stays for: product and service names, Push-to-talk and PTT, the technical names and abbreviations in "Words that stay in English", file names, paths, commands, codec names, units and key names (Ctrl+K, Shift, Enter, Esc, Tab). "Beta" is written "ベータ", "Ping" stays "Ping".
- `{{placeholders}}` and tags are copied exactly; Japanese usually moves them before the verb ("{{server}}に接続", "{{channel}}を移動しますか？"). Pick particles that fit any value of the placeholder.
- Operating-system menu paths use the names of the Japanese OS ("システム設定 → プライバシーとセキュリティ → アクセシビリティ"), because the user's system shows them in Japanese.
- Plurals: Japanese has only the `_other` form (CLDR: no grammatical number). Write `{{count}}` with the fitting counter: 人 for people, 件 for messages, notifications, results and items in a list, 個 for channels, servers and other things, 台 for cameras, 枚 for pictures, 日 / 時間 / 分 / 秒 for durations.
- The chat input already handles IME composition: Enter that confirms a kana–kanji conversion does not send the message. The hint "Enterで送信" refers to Enter outside composition.

| English                        | Japanese                                      | Note                                                                                               |
| ------------------------------ | --------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| channel / sub-channel          | チャンネル / サブチャンネル                   |                                                                                                    |
| server                         | サーバー                                      | "Mumbleサーバー"                                                                                   |
| member                         | メンバー                                      |                                                                                                    |
| friend                         | フレンド                                      | not "友達"                                                                                         |
| join / leave (channel, party)  | 参加 / 退出                                   |                                                                                                    |
| connect / disconnect           | 接続 / 切断                                   | reconnect "再接続"                                                                                 |
| mute / unmute                  | ミュート / ミュート解除                       | "mute for me" (local) is "自分だけミュート"                                                        |
| deafen                         | スピーカーミュート                            | as Discord; undeafen "スピーカーミュート解除"                                                      |
| server mute / server deafen    | サーバーミュート / サーバースピーカーミュート |                                                                                                    |
| talking                        | 発言中                                        | talk mode "発言モード"                                                                             |
| whisper / shout                | ささやき / シャウト                           | as the Japanese Mumble client                                                                      |
| listen (to a channel)          | 聞く                                          | "チャンネルを聞く", "聞いています"                                                                 |
| follow / unfollow              | フォロー / フォローを解除                     |                                                                                                    |
| voice activation               | 音声アクティベーション                        |                                                                                                    |
| noise suppression              | ノイズ抑制                                    |                                                                                                    |
| echo cancellation              | エコーキャンセル                              |                                                                                                    |
| low-latency mode               | 低遅延モード                                  |                                                                                                    |
| positional audio               | 位置オーディオ                                |                                                                                                    |
| screen share                   | 画面共有                                      | "画面を共有" as button                                                                             |
| camera / camera room           | カメラ / カメラルーム                         |                                                                                                    |
| watch party                    | ウォッチパーティー                            | "一緒に見る" for "Watch together"                                                                  |
| media area                     | メディアエリア                                |                                                                                                    |
| relay                          | リレー                                        |                                                                                                    |
| direct (connection)            | 直接                                          | "直接接続"                                                                                         |
| peer-to-peer                   | ピアツーピア                                  | "P2P" where English writes P2P                                                                     |
| end-to-end encrypted           | エンドツーエンド暗号化                        |                                                                                                    |
| identity                       | アイデンティティ                              | the client certificate; not "ID" (used for user ID, session ID)                                    |
| certificate / fingerprint      | 証明書 / フィンガープリント                   |                                                                                                    |
| register / registered          | 登録 / 登録済み                               | unregistered "未登録"                                                                              |
| kick / ban / unban             | キック / BAN / BANを解除                      | as Japanese gaming communities write it                                                            |
| permission                     | 権限                                          |                                                                                                    |
| plugin                         | プラグイン                                    | official / unofficial "公式 / 非公式"                                                              |
| repository                     | リポジトリ                                    |                                                                                                    |
| security score / risk          | セキュリティスコア / リスク                   | low/medium/high risk "低リスク / 中リスク / 高リスク"                                              |
| settings                       | 設定                                          | quick settings "クイック設定"                                                                      |
| appearance / theme             | 外観 / テーマ                                 | dark / light "ダーク / ライト"                                                                     |
| notification                   | 通知                                          |                                                                                                    |
| Do Not Disturb                 | 応答不可                                      | as Windows; in 「 」 inside a sentence when it names the setting                                   |
| private message                | プライベートメッセージ                        | message request "メッセージリクエスト", chat request "チャットリクエスト"                          |
| mention                        | メンション                                    |                                                                                                    |
| read aloud                     | 読み上げ                                      |                                                                                                    |
| overlay / in-game overlay      | オーバーレイ / ゲーム内オーバーレイ           |                                                                                                    |
| hotkey / shortcut              | ホットキー / ショートカット                   |                                                                                                    |
| recording                      | 録音                                          | the call audio; "録画" only for video                                                              |
| update                         | アップデート                                  | "更新" for refresh and for updating Mumcord itself in short labels ("Mumcordを更新")               |
| save / cancel / close / delete | 保存 / キャンセル / 閉じる / 削除             |                                                                                                    |
| dismiss                        | 閉じる                                        | a notice or toast                                                                                  |
| discard                        | 破棄                                          | unsaved changes                                                                                    |
| quit                           | 終了                                          | "Mumcordを終了"                                                                                    |
| try again / retry              | 再試行                                        | as a button; in a sentence "もう一度お試しください"                                                |
| Not now / later                | 後で                                          |                                                                                                    |
| Got it                         | 了解                                          |                                                                                                    |
| What's new                     | 新機能                                        | changelog "変更履歴"                                                                               |
| pop out                        | 別ウィンドウで開く                            |                                                                                                    |
| full screen                    | 全画面表示                                    |                                                                                                    |
| Auto (option)                  | 自動                                          |                                                                                                    |
| image / picture                | 画像                                          | the video picture of a share or camera is "映像"                                                   |
| sound / audio                  | サウンド / オーディオ / 音声                  | sound effects "サウンド", devices and settings "オーディオ", a person's voice or audio data "音声" |
| volume                         | 音量                                          |                                                                                                    |
| bitrate / frame rate           | ビットレート / フレームレート                 |                                                                                                    |
| graphics card / processor      | グラフィックカード / プロセッサー             |                                                                                                    |
| secure storage / keychain      | セキュアストレージ / キーチェーン             |                                                                                                    |
| Beta / New (badges)            | ベータ / 新機能                               |                                                                                                    |
| live (badge)                   | ライブ                                        |                                                                                                    |
### 한국어 (ko)

Korean follows the UI Korean of the large apps (Windows, Android, Discord, KakaoTalk): everyday words, with the English loanword in Hangul where that is what people really say ("서버", "채널", "플러그인"), and the native word where apps use one ("설정", "알림", "음소거").

- Register: the polite **합니다/하세요** style (하십시오체 for statements, 해요체 only for Aaron, the tips helper, who speaks in a friendly "-요" voice). Korean apps never address the user in 반말; this is the second exception to the informal rule above. Sentences end in "-습니다/-ㅂ니다"; instructions use "-하세요" ("다시 시도하세요"). Do not write "당신"; leave "you" out, or use "내" ("내 서버", "내 채널") where English says "your".
- Buttons, menu entries, tabs and badges are short noun phrases or verb stems, never sentences: "저장", "취소", "참가", "음소거 해제", "다시 시도". States and short labels end in a noun or "-됨/-음" ("연결됨", "꺼짐", "저장 안 됨"). Titles that ask something end in "-할까요?" ("서버를 삭제할까요?").
- Particles after `{{placeholders}}` and Latin names: Korean particles change with the last sound of the word before them (을/를, 이/가, 은/는, 와/과, (으)로), which a placeholder cannot know. Prefer wording that needs no such particle: put the placeholder before a noun ("{{server}} 서버 옵션"), use particles that never change (에, 에서, 의, 에게, 도, 만, 까지, 부터), or end the label with a colon ("듣는 중: {{track}}"). For a person, add "님" ("{{name}}님이", "{{name}}님에게"), which also reads politely. Where none of that works, use the combined form that Windows and Android use: "을(를)", "이(가)", "은(는)", "와(과)", "(으)로".
- Latin script stays for: product and service names (Mumcord, Mumble, mumpeer, mumbot, YouTube, Spotify, Twitch, GitHub, Discord, TeamSpeak, Steam), Push-to-talk and PTT, the technical names and abbreviations in "Words that stay in English" (Opus, TLS, QUIC, P2P, SHA-256, RNNoise, VAD, Mumble Link, GIF, URL, ID, IP, CPU, GPU, HTML), codec and file names, paths, commands, key names (Ctrl+K, Shift, Enter, Esc, Tab) and operating-system menu paths that the English text quotes. "OK" is "확인", "Beta" is "베타". "Peer-to-peer" is written "P2P".
- Units are attached without a space, as Korean software does: "20ms", "64kbit/s", "10MB", "30fps", "50%". Counted nouns use counters: "{{count}}개" (things), "{{count}}명" (people), "{{count}}대" (cameras), "{{count}}곳" (websites), "{{count}}분/초/시간/일" (time).
- Plurals: Korean has no grammatical number; CLDR gives it only the `_other` form, like Chinese. Write `{{count}}` with the right counter.
- Punctuation: full sentences end with "."; labels, buttons and titles have none. Brackets follow the word without a space ("오디오 처리(평균 / 최대)"), as Windows does. Quotes are “ ”, the ellipsis is "…". Names of buttons, tabs and settings inside a sentence are written exactly as their label and put in “ ” when the sentence would otherwise be unclear ("“모두 허용”", "설정 → 개인정보 보호").
- Spacing (띄어쓰기) follows the standard rules. Lines break only at spaces, as in other Korean software: `ui/src/theme/global.css` sets `word-break: keep-all` for `:lang(ko)`, so keep the spaces of normal Korean spelling or long labels cannot wrap.

| English               | Korean                             | Note                                                         |
| --------------------- | ---------------------------------- | ------------------------------------------------------------ |
| channel               | 채널                               | "{{channel}} 채널" when a particle would follow              |
| sub-channel           | 하위 채널                          | parent channel "상위 채널"                                   |
| server                | 서버                               | "Mumble 서버"                                                |
| server browser        | 서버 브라우저                      | public servers "공개 서버"                                   |
| screen share          | 화면 공유                          | share your screen "내 화면 공유"                             |
| camera                | 카메라                             | counter "대"                                                 |
| watch party           | 같이 보기                          | as Discord's "Watch Together"                                |
| watch (verb)          | 보기 / 시청                        | button "보기"; viewer "시청자"; watching "시청 중"           |
| player                | 플레이어                           |                                                              |
| playlist              | 재생목록                           |                                                              |
| plugin                | 플러그인                           |                                                              |
| media area / stage    | 미디어 영역                        |                                                              |
| whisper / shout       | 귓속말 / 외치기                    | whispering "귓속말하는 중"                                   |
| Push-to-talk          | Push-to-talk                       | Latin, as in every language; "Push-to-talk 키"; PTT stays    |
| voice activity        | 음성 감지                          | as Discord                                                   |
| mute / unmute         | 음소거 / 음소거 해제               | muted "음소거됨"; mute for me "나에게만 음소거"              |
| deafen / undeafen     | 헤드셋 음소거 / 헤드셋 음소거 해제 | as Discord                                                   |
| friend                | 친구                               | friend request "친구 요청"                                   |
| private message       | 개인 메시지                        | direct message "다이렉트 메시지"                             |
| message               | 메시지                             |                                                              |
| edited                | (수정됨)                           | the marker on an edited chat message                         |
| Message deleted       | 삭제된 메시지입니다                | placeholder left by a deleted message                        |
| notification          | 알림                               | mute notifications "알림 끄기"                               |
| settings              | 설정                               |                                                              |
| profile / avatar      | 프로필 / 아바타                    | profile picture "프로필 사진"                                |
| badge                 | 배지                               |                                                              |
| overlay               | 오버레이                           | in-game overlay "게임 내 오버레이"                           |
| join / leave          | 참가 / 나가기                      | joined (a channel) "들어왔습니다"                            |
| connect / disconnect  | 연결 / 연결 끊기                   | connected "연결됨"; reconnect "다시 연결"                    |
| certificate           | 인증서                             | fingerprint "지문"                                           |
| identity              | 신원                               |                                                              |
| kick                  | 추방                               |                                                              |
| ban / unban           | 접속 금지 / 접속 금지 해제         | ban list "접속 금지 목록"; not "차단", which is block        |
| block / unblock       | 차단 / 차단 해제                   | blocking a person for yourself                               |
| move                  | 이동                               |                                                              |
| comment               | 코멘트                             | the Mumble profile comment; "About you" is "자기소개"        |
| user / username       | 사용자 / 사용자 이름               | nickname "닉네임"                                            |
| register              | 등록                               | registered "등록됨"; unregister "등록 해제"                  |
| admin                 | 관리자                             | the Admin menu "관리"                                        |
| permission            | 권한                               |                                                              |
| invite                | 초대                               |                                                              |
| tray                  | 시스템 트레이                      | minimise to tray "트레이로 최소화"                           |
| pin / unpin           | 고정 / 고정 해제                   |                                                              |
| reaction / emoji      | 반응 / 이모지                      |                                                              |
| file / file sharing   | 파일 / 파일 공유                   |                                                              |
| upload / download     | 업로드 / 다운로드                  |                                                              |
| stream / live         | 스트림 / 라이브                    | the live badge "라이브"                                      |
| chat                  | 채팅                               |                                                              |
| voice                 | 음성                               | "음성 채널", "음성 설정"                                     |
| relay                 | 릴레이                             | relay bot "릴레이 봇"                                        |
| online / offline      | 온라인 / 오프라인                  |                                                              |
| mention               | 멘션                               |                                                              |
| activity              | 활동                               |                                                              |
| follow / unfollow     | 팔로우 / 언팔로우                  | following "팔로우 중"                                        |
| repository            | 저장소                             |                                                              |
| install / uninstall   | 설치 / 제거                        |                                                              |
| update                | 업데이트                           |                                                              |
| volume                | 볼륨                               |                                                              |
| microphone            | 마이크                             |                                                              |
| speaker / headphones  | 스피커 / 헤드폰                    | the person speaking "발언자"; priority speaker "우선 발언자" |
| noise suppression     | 소음 억제                          |                                                              |
| echo cancellation     | 에코 제거                          |                                                              |
| hotkey / shortcut     | 단축키                             |                                                              |
| theme                 | 테마                               | dark / light "다크 / 라이트"                                 |
| appearance            | 모양                               |                                                              |
| language              | 언어                               |                                                              |
| tip                   | 팁                                 |                                                              |
| wizard                | 설정 마법사                        |                                                              |
| import / export       | 가져오기 / 내보내기                |                                                              |
| link (channels)       | 연결                               | linked channels "연결된 채널"; a web link is "링크"          |
| favourite             | 즐겨찾기                           |                                                              |
| password              | 비밀번호                           |                                                              |
| save / cancel         | 저장 / 취소                        |                                                              |
| delete / remove       | 삭제                               | uninstalling a program is "제거"                             |
| close / dismiss       | 닫기                               | turn on / off "켜기 / 끄기"; on / off states "켜짐 / 꺼짐"   |
| discard               | 버리기                             | unsaved changes "변경 사항 버리기"                           |
| search                | 검색                               |                                                              |
| error                 | 오류                               |                                                              |
| low-latency mode      | 저지연 모드                        |                                                              |
| end-to-end encrypted  | 종단 간 암호화                     |                                                              |
| privacy               | 개인정보 보호                      |                                                              |
| official / unofficial | 공식 / 비공식                      |                                                              |
| edit / change         | 편집 / 변경                        |                                                              |
| quit                  | 종료                               |                                                              |
| try again / retry     | 다시 시도                          |                                                              |
| restart               | 다시 시작                          | "다시 시작하여 업데이트"                                     |
| encoder / decoder     | 인코더 / 디코더                    |                                                              |
| Do Not Disturb        | 방해 금지                          |                                                              |
| image / picture       | 이미지 / 사진                      | a profile picture "사진"                                     |
| sound                 | 소리                               | test sound "테스트 사운드"                                   |
| details               | 세부 정보                          |                                                              |
| status                | 상태                               |                                                              |
| group / member        | 그룹 / 멤버                        |                                                              |
| clear                 | 지우기                             | history "기록 지우기"                                        |
| risk / trust          | 위험 / 신뢰                        | high risk "높은 위험", "고위험"                              |
| security score        | 보안 점수                          | points "점"                                                  |
| got it                | 확인                               |                                                              |
| what's new            | 새로운 기능                        |                                                              |
| pop out               | 새 창으로 열기                     |                                                              |
| not now / later       | 나중에                             |                                                              |

### Lietuvių (lt)

Register: informal "tu" (tu, tavo, tave; imperatives naudok, pasirink, spustelėk), never "jūs"/"jūsų"/-kite. Buttons: infinitive verb, as in Windows/Firefox lt ("Prisijungti", "Išsaugoti", "Įdiegti"). Gender: generic masculine, never "(-a)"/"(-usi)" markers; prefer neutral wording when easy. Brand names Mumcord/Mumble bare, without „“; use "programa/programoje Mumcord" when a case is needed. Quotes „…“.

| English                     | Lithuanian                          | Note                                                                                             |
| --------------------------- | ----------------------------------- | ------------------------------------------------------------------------------------------------ |
| channel                     | kanalas                             |                                                                                                  |
| sub-channel                 | pokanalis                           | not "subkanalas"                                                                                 |
| server                      | serveris                            |                                                                                                  |
| server browser              | serverių naršyklė                   |                                                                                                  |
| screen share                | ekrano bendrinimas                  |                                                                                                  |
| share your screen           | bendrinti ekraną                    | button "Bendrinti ekraną"                                                                        |
| camera                      | kamera                              |                                                                                                  |
| watch party                 | bendra peržiūra                     | not "žiūrėjimas kartu", "bendras žiūrėjimas"                                                     |
| player                      | grotuvas                            |                                                                                                  |
| playlist                    | grojaraštis                         |                                                                                                  |
| plugin                      | papildinys                          |                                                                                                  |
| stage                       | scena                               |                                                                                                  |
| whisper                     | šnibždėti (verb), šnibždesys (noun) | permission label noun: "Šnibždėjimas" (like Kalbėjimas); not "šnabždėti"/"šnabždėjimas" (unsure) |
| Push-to-talk                | Push-to-talk                        | stays English per glossary; not "Spausk ir kalbėk"                                               |
| voice activity              | balso aktyvumas                     | not "balso aktyvavimas"                                                                          |
| push to mute                | Push-to-mute                        | mirror of Push-to-talk (unsure)                                                                  |
| mute                        | nutildyti / nutildytas              |                                                                                                  |
| deafen                      | išjungti garsą / garsas išjungtas   | not "apkurtinti"                                                                                 |
| friend                      | draugas                             |                                                                                                  |
| friend request              | draugystės užklausa                 |                                                                                                  |
| direct message              | privati žinutė                      | same as private message                                                                          |
| private message             | privati žinutė                      |                                                                                                  |
| message                     | žinutė                              | chat messages; not "pranešimas"                                                                  |
| edited                      | redaguota                           | the marker on an edited chat message, in brackets                                                |
| Message deleted             | Žinutė ištrinta                     | placeholder left by a deleted chat message; never "unsent"                                       |
| notification                | pranešimas                          |                                                                                                  |
| settings                    | nustatymai                          |                                                                                                  |
| profile                     | profilis                            |                                                                                                  |
| avatar                      | avataras                            |                                                                                                  |
| badge                       | ženklelis                           | not "ženkliukas"                                                                                 |
| overlay                     | perdanga                            |                                                                                                  |
| join                        | prisijungti                         |                                                                                                  |
| leave                       | išeiti                              | not "palikti"                                                                                    |
| connect                     | prisijungti                         | state: "prisijungta"                                                                             |
| disconnect                  | atsijungti                          | state: "atsijungta"                                                                              |
| certificate                 | sertifikatas                        |                                                                                                  |
| ban                         | uždrausti / draudimas               | not "užblokuoti" (that is block)                                                                 |
| kick                        | išmesti                             |                                                                                                  |
| move                        | perkelti                            |                                                                                                  |
| comment                     | komentaras                          |                                                                                                  |
| nickname                    | slapyvardis                         |                                                                                                  |
| username                    | naudotojo vardas                    |                                                                                                  |
| register                    | registruotis / užregistruotas       |                                                                                                  |
| admin                       | administratorius                    | no bare "Admin"                                                                                  |
| permission                  | leidimas                            | as Android; also for server ACL instead of "teisė" (unsure)                                      |
| invite                      | kvietimas / pakviesti               |                                                                                                  |
| tray                        | sistemos dėklas                     | short "dėklas"                                                                                   |
| pin                         | prisegti / prisegta                 |                                                                                                  |
| pin a version               | užfiksuoti versiją                  | not "prisegti" (unsure)                                                                          |
| ping                        | ping                                | gaming loanword (unsure)                                                                         |
| reaction                    | reakcija                            |                                                                                                  |
| emoji                       | jaustukas                           |                                                                                                  |
| file                        | failas                              |                                                                                                  |
| upload                      | įkelti / įkėlimas                   | bandwidth: "išsiuntimo sparta" (unsure)                                                          |
| stream                      | srautas                             |                                                                                                  |
| viewer                      | žiūrovas                            | image viewer: "paveikslėlių peržiūra"                                                            |
| live                        | Tiesiogiai                          | as LRT's "TIESIOGIAI" badge                                                                      |
| chat                        | pokalbis                            |                                                                                                  |
| mention                     | paminėjimas / paminėti              |                                                                                                  |
| activity                    | veikla                              |                                                                                                  |
| follow                      | sekti                               |                                                                                                  |
| repository                  | saugykla                            |                                                                                                  |
| install                     | įdiegti                             |                                                                                                  |
| update                      | atnaujinti (verb), naujinys (noun)  | not "naujinti" for button                                                                        |
| volume                      | garsumas                            |                                                                                                  |
| microphone                  | mikrofonas                          |                                                                                                  |
| speaker                     | garsiakalbis                        | talking person: "kalbėtojas"                                                                     |
| headphones                  | ausinės                             |                                                                                                  |
| noise suppression           | triukšmo slopinimas                 |                                                                                                  |
| echo cancellation           | aido slopinimas                     | not "aido pašalinimas"                                                                           |
| hotkey                      | spartusis klavišas                  |                                                                                                  |
| shortcut                    | spartusis klavišas                  |                                                                                                  |
| theme                       | tema                                |                                                                                                  |
| dark                        | tamsi                               |                                                                                                  |
| light                       | šviesi                              | strength levels: "silpnas", not "lengva"                                                         |
| tip                         | patarimas                           |                                                                                                  |
| wizard                      | vediklis                            | not "vedlys"                                                                                     |
| import                      | importuoti                          |                                                                                                  |
| link                        | nuoroda                             | channel link (Mumble): "susieti / susiejimas", not "sąsaja"                                      |
| favourite / favorite        | mėgstamiausias / mėgstamiausi       | not "mėgstamas"                                                                                  |
| user                        | naudotojas                          | not "vartotojas"                                                                                 |
| save                        | išsaugoti                           | current majority; "įrašyti" for audio recording only                                             |
| reset                       | atkurti                             | restore defaults only; not "atstatyti"                                                           |
| reset data / content, clear | išvalyti                            | plugin data, user comments/avatars (unsure)                                                      |
| options                     | parinktys                           |                                                                                                  |
| relay                       | perdavimo mazgas                    | not "retransliatorius" (unsure)                                                                  |
| peer-to-peer                | P2P                                 | no English "peer-to-peer" in text                                                                |
| keychain / keyring          | sistemos raktų saugykla             | not "raktinė", "raktų pakabukas"                                                                 |
| online / offline            | prisijungęs / neprisijungęs         | generic masculine                                                                                |
| play (media)                | leisti                              | not "groti"                                                                                      |

### Latviešu (lv)

Register: informal "tu" (tu, tev, tevi, tavs/tava; instructions in 2nd person singular imperative: "Izvēlies", "Pievienojies"), never "jūs"/"jūsu". Buttons: infinitive, as in Windows/Firefox lv ("Saglabāt", "Pievienoties", "Instalēt").

| English                  | Latvian                                              | Note                                                                                                                                        |
| ------------------------ | ---------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| channel                  | kanāls                                               |                                                                                                                                             |
| sub-channel              | apakškanāls                                          |                                                                                                                                             |
| server                   | serveris                                             |                                                                                                                                             |
| server browser           | serveru pārlūks                                      | (unsure)                                                                                                                                    |
| screen share             | ekrāna kopīgošana                                    |                                                                                                                                             |
| share your screen        | kopīgot ekrānu                                       |                                                                                                                                             |
| camera                   | kamera                                               |                                                                                                                                             |
| watch party              | kopīga skatīšanās                                    |                                                                                                                                             |
| player                   | atskaņotājs                                          |                                                                                                                                             |
| playlist                 | atskaņošanas saraksts                                | not shortened to "saraksts"                                                                                                                 |
| plugin                   | spraudnis                                            | as Firefox lv                                                                                                                               |
| stage                    | skatuve                                              | (unsure)                                                                                                                                    |
| whisper                  | čukstēt; noun čuksts                                 |                                                                                                                                             |
| Push-to-talk             | Push-to-talk                                         | stays English; "Push-to-talk taustiņš"                                                                                                      |
| voice activity           | balss aktivitāte                                     | also in search terms                                                                                                                        |
| mute                     | apklusināt; apklusināts                              | was mixed with "izslēgt mikrofonu/skaņu"                                                                                                    |
| deafen                   | izslēgt skaņu; skaņa izslēgta                        | not "apkurlināt"                                                                                                                            |
| friend                   | draugs                                               |                                                                                                                                             |
| friend request           | drauga pieprasījums                                  | (unsure)                                                                                                                                    |
| direct message           | tiešā ziņa                                           |                                                                                                                                             |
| private message          | privātā ziņa                                         | definite form, not "privāta ziņa"                                                                                                           |
| message                  | ziņa                                                 | not "ziņojums" (sounds like report)                                                                                                         |
| edited                   | rediģēts                                             | the marker on an edited chat message, in brackets                                                                                           |
| Message deleted          | Ziņa izdzēsta                                        | placeholder left by a deleted chat message; never "unsent"                                                                                  |
| notification             | paziņojums                                           |                                                                                                                                             |
| settings                 | iestatījumi                                          |                                                                                                                                             |
| profile                  | profils                                              |                                                                                                                                             |
| avatar                   | avatars                                              | not "avatārs"                                                                                                                               |
| badge                    | nozīmīte                                             | also "Beta nozīmīte", not "zīme"                                                                                                            |
| overlay                  | pārklājums                                           |                                                                                                                                             |
| join                     | pievienoties                                         |                                                                                                                                             |
| leave                    | pamest                                               | "iziet" only for full screen/view                                                                                                           |
| connect                  | savienoties; savienots                               | button "Savienoties"; in sentences about the user prefer neutral "savienojums ir aktīvs" / "Nav savienojuma" over masculine "esi savienots" |
| disconnect               | atvienoties; atvienots                               |                                                                                                                                             |
| certificate              | sertifikāts                                          |                                                                                                                                             |
| ban                      | liegt piekļuvi; noun liegums; unban "atcelt liegumu" | server ban; kept apart from block (unsure)                                                                                                  |
| block (user)             | bloķēt; bloķēts; atbloķēt                            | local block-user feature only                                                                                                               |
| kick                     | izmest                                               |                                                                                                                                             |
| move                     | pārvietot                                            |                                                                                                                                             |
| comment                  | komentārs                                            |                                                                                                                                             |
| nickname                 | segvārds                                             | (unsure)                                                                                                                                    |
| username                 | lietotājvārds                                        |                                                                                                                                             |
| register                 | reģistrēties; reģistrēts                             | "Reģistrēt sevi" → "Reģistrēties"                                                                                                           |
| admin                    | administrators                                       | "Admin" alone → "Administrators"                                                                                                            |
| permission               | atļauja                                              |                                                                                                                                             |
| invite                   | uzaicināt; uzaicinājums                              | not "ielūgums"                                                                                                                              |
| tray                     | sistēmas paplāte                                     | (unsure)                                                                                                                                    |
| pin                      | piespraust; piesprausts                              |                                                                                                                                             |
| reaction                 | reakcija                                             |                                                                                                                                             |
| emoji                    | emocijzīme                                           | (unsure)                                                                                                                                    |
| file                     | fails                                                |                                                                                                                                             |
| upload                   | augšupielādēt; augšupielāde                          |                                                                                                                                             |
| stream                   | straume                                              | (unsure)                                                                                                                                    |
| viewer                   | skatītājs                                            | "attēlu skatītājs" for image viewer OK                                                                                                      |
| live                     | Tiešraide                                            | badge translated                                                                                                                            |
| chat                     | tērzēšana                                            | not colloquial "čats"                                                                                                                       |
| mention                  | pieminēt; pieminējums                                |                                                                                                                                             |
| activity                 | aktivitāte                                           | "darbību vēsture" OK for history                                                                                                            |
| follow                   | sekot                                                |                                                                                                                                             |
| repository               | krātuve                                              | not "repozitorijs"                                                                                                                          |
| install                  | instalēt                                             |                                                                                                                                             |
| update                   | atjaunināt; atjauninājums                            |                                                                                                                                             |
| volume                   | skaļums                                              |                                                                                                                                             |
| microphone               | mikrofons                                            |                                                                                                                                             |
| speaker                  | skaļrunis (device); runātājs (person)                |                                                                                                                                             |
| headphones               | austiņas                                             |                                                                                                                                             |
| noise suppression        | trokšņu slāpēšana                                    |                                                                                                                                             |
| echo cancellation        | atbalss slāpēšana                                    |                                                                                                                                             |
| push to mute             | Push-to-mute                                         | kept like Push-to-talk (unsure)                                                                                                             |
| hotkey                   | īsinājumtaustiņš                                     |                                                                                                                                             |
| shortcut                 | īsinājumtaustiņš                                     | same as hotkey                                                                                                                              |
| theme                    | motīvs                                               |                                                                                                                                             |
| dark                     | tumšs                                                |                                                                                                                                             |
| light                    | gaišs (theme); vājš (strength)                       |                                                                                                                                             |
| tip                      | padoms                                               |                                                                                                                                             |
| wizard                   | vednis                                               |                                                                                                                                             |
| import                   | importēt                                             |                                                                                                                                             |
| link                     | saite                                                |                                                                                                                                             |
| favourite / favorite     | izlase                                               |                                                                                                                                             |
| ping                     | ping                                                 | loanword, as gaming use                                                                                                                     |
| Beta                     | Beta                                                 |                                                                                                                                             |
| relay                    | relejs                                               | not "retranslators"                                                                                                                         |
| codec                    | kodeks                                               | (unsure)                                                                                                                                    |
| peer-to-peer             | vienādranga (savienojumi)                            | (unsure)                                                                                                                                    |
| storage / secure storage | glabāšana; drošā glabātuve                           | "krātuve" is only repository (unsure)                                                                                                       |
| jitter buffer            | trīces buferis                                       | (unsure)                                                                                                                                    |
| Aaron (mascot)           | Aarons (Aarona, Aaronu)                              | declined like a Latvian name (unsure)                                                                                                       |
| quotation marks          | „…”                                                  | U+201E … U+201D everywhere                                                                                                                  |

### Malti (mt)

Register: informal singular "int" (2nd person singular verbs: "tista'", "għandek", "tiegħek"), never plural/formal "intom"/"Sinjur". Buttons: imperative 2nd person singular, shortest form ("Żid", "Issejvja", "Ingħaqad", "Ikkonnettja").

| English                            | Maltese                                                 | Note                                                         |
| ---------------------------------- | ------------------------------------------------------- | ------------------------------------------------------------ |
| channel                            | kanal (pl. kanali)                                      |                                                              |
| sub-channel                        | sottokanal (pl. sottokanali)                            |                                                              |
| server                             | server (pl. servers)                                    | loanword is the normal word                                  |
| server browser                     | browser tas-servers                                     | (unsure)                                                     |
| screen share                       | qsim tal-iskrin                                         |                                                              |
| share your screen                  | aqsam l-iskrin tiegħek                                  |                                                              |
| screen (sharedScreen, full screen) | skrin; skrin sħiħ                                       | fixes "Scherm", "Scherm sħiħ", "skjer sħiħ"                  |
| camera                             | kamera                                                  |                                                              |
| watch party                        | ħarsa flimkien                                          | not English "watch party" (unsure)                           |
| player                             | plejer                                                  | Maltese spelling of the loanword; not "player" (unsure)      |
| playlist                           | lista tad-daqq                                          | not "playlist"/"lista" (unsure)                              |
| plugin                             | plugin (pl. plugins)                                    | not "plagin" (unsure)                                        |
| stage                              | palk                                                    |                                                              |
| whisper                            | bisbis (noun); ibbisbes (verb)                          | not "tiflisja", "tuħsi" (unsure)                             |
| Push-to-talk                       | Push-to-talk                                            | stays English, "il-push-to-talk"                             |
| voice activity                     | attività tal-vuċi                                       | "vuċi", not "leħen"                                          |
| mute                               | sikket (button); imsikket (state)                       | not "mutja", "mutat", "Muted" (unsure)                       |
| deafen                             | itfi s-smigħ (button); bla smigħ (state)                |                                                              |
| friend                             | ħabib (pl. ħbieb)                                       |                                                              |
| friend request                     | talba ta' ħbiberija                                     |                                                              |
| private / direct message           | messaġġ privat                                          |                                                              |
| message                            | messaġġ (pl. messaġġi)                                  |                                                              |
| edited                             | editjat                                                 | the marker on an edited chat message, in brackets            |
| Message deleted                    | Il-messaġġ tħassar                                      | placeholder left by a deleted chat message; never "unsent"   |
| notification                       | notifika (pl. notifiki)                                 |                                                              |
| settings                           | issettjar                                               | not English "settings" (unsure)                              |
| profile                            | profil                                                  |                                                              |
| avatar                             | avatar                                                  | loanword is the normal word                                  |
| badge                              | badge                                                   | loanword (unsure)                                            |
| overlay                            | overlay                                                 | loanword, "l-overlay" (unsure)                               |
| join                               | ingħaqad                                                | permission name "Enter": "Dħul"                              |
| leave                              | itlaq                                                   | "ħalli" means "let"; full screen: "oħroġ mill-iskrin sħiħ"   |
| connect                            | ikkonnettja; konness                                    | not "qabbad"                                                 |
| disconnect                         | skonnettja; skonness                                    | not "skonnettjat"                                            |
| certificate                        | ċertifikat                                              |                                                              |
| ban                                | ipprojbixxi (verb); projbizzjoni (pl. projbizzjonijiet) | not "banna", "projbimenti"                                   |
| kick                               | keċċi                                                   | not "kik"                                                    |
| move                               | mexxi                                                   | not "iċċaqlaq"                                               |
| comment                            | kumment (pl. kummenti)                                  | not "kummentarju"                                            |
| nickname                           | laqam                                                   |                                                              |
| username                           | isem tal-utent                                          |                                                              |
| register                           | irreġistra; reġistrat                                   |                                                              |
| admin                              | amministratur; amministrazzjoni                         |                                                              |
| permission                         | permess (pl. permessi)                                  |                                                              |
| invite                             | stieden (verb); stedina (pl. stediniet)                 |                                                              |
| tray                               | żona tan-notifiki                                       | as in Windows; not "tray" (unsure)                           |
| pin                                | iffissa; iffissat                                       | "waħħal" is reserved for paste (unsure)                      |
| paste                              | waħħal; imwaħħal                                        | as in Maltese Windows                                        |
| reaction                           | reazzjoni                                               |                                                              |
| emoji                              | emoji                                                   |                                                              |
| file                               | fajl (pl. fajls)                                        |                                                              |
| upload                             | tella' (verb); upload (noun)                            | (unsure)                                                     |
| stream                             | xandira                                                 | not "fluss" (unsure)                                         |
| viewer                             | spettatur (pl. spettaturi)                              | not "telespettatur"; image viewer: "wiri tal-istampi"        |
| live                               | dirett; "live level": livell fil-ħin reali              | not "Live" (unsure)                                          |
| chat                               | chat ("iċ-chat")                                        | loanword is the normal word                                  |
| mention                            | semma (verb); referenza (noun)                          | (unsure)                                                     |
| activity                           | attività                                                |                                                              |
| follow                             | segwi                                                   |                                                              |
| repository                         | repożitorju                                             |                                                              |
| install                            | installa; installat                                     |                                                              |
| update                             | aġġorna (verb); aġġornament (noun)                      |                                                              |
| volume                             | volum                                                   |                                                              |
| microphone                         | mikrofonu                                               |                                                              |
| speaker (device)                   | spiker (pl. spikers)                                    |                                                              |
| speaker (person talking)           | kelliem                                                 |                                                              |
| headphones                         | headphones                                              | loanword (unsure)                                            |
| noise suppression                  | tnaqqis tal-istorbju                                    | not "tneħħija tal-istorbju"                                  |
| echo cancellation                  | tneħħija tal-eku                                        |                                                              |
| push to mute                       | Push-to-mute                                            | like Push-to-talk (unsure)                                   |
| hotkey / shortcut                  | shortcut (pl. shortcuts)                                | loanword (unsure)                                            |
| add                                | żid                                                     | correct imperative; "iżid" means "he adds" (unsure)          |
| remove                             | neħħi                                                   |                                                              |
| delete                             | ħassar                                                  |                                                              |
| save                               | issejvja                                                | not "salva"                                                  |
| cancel                             | ikkanċella                                              |                                                              |
| close                              | agħlaq                                                  |                                                              |
| key (keyboard)                     | buttuna (pl. buttuni)                                   | same word as button; "ċavetta" only for crypto keys (unsure) |
| key (signing/crypto)               | ċavetta                                                 |                                                              |
| fingerprint (certificate/key)      | marka diġitali                                          | not "fingerprint", "marka tas-swaba'"                        |
| online / offline                   | online / offline                                        | loanword; not "onlajn/offlajn"                               |
| media                              | midja                                                   |                                                              |
| relay                              | relay                                                   | loanword (unsure)                                            |
| preview                            | preview (pl. previews)                                  | loanword (unsure)                                            |
| Typography                         | ' (ASCII apostrophe), “…” quotes, …                     |                                                              |

### Norsk bokmål (nb)

Register: informal "du/deg/din" everywhere, as in Norwegian Windows, Android and Discord; never "De". Short and plain, sentence case (only the first word and names are capitalised). Buttons: plain imperative ("Lagre", "Flytt", "Koble til", "Bli med"). Feminine nouns take the common -en ending ("boken", "siden"), not the a-ending. Norwegian quotation marks «…». The system languages `no` (generic Norwegian) and `nn` (Nynorsk) fall back to this Bokmål translation.

| English                       | Norwegian Bokmål                            | Note                                                                |
| ----------------------------- | ------------------------------------------- | ------------------------------------------------------------------- |
| channel                       | kanal                                       |                                                                     |
| sub-channel                   | underkanal                                  |                                                                     |
| server                        | server (pl. servere)                        |                                                                     |
| server browser                | serveroversikt                              | (unsure)                                                            |
| screen share                  | skjermdeling                                |                                                                     |
| share your screen             | del skjermen din                            |                                                                     |
| camera                        | kamera                                      |                                                                     |
| watch party                   | felles visning                              | not "watch party"; (unsure)                                         |
| player                        | avspiller                                   |                                                                     |
| playlist                      | spilleliste                                 | as in Spotify nb                                                    |
| plugin                        | tillegg (pl. tillegg)                       | as Firefox nb; compounds "tilleggsinnstillinger"; never "plugin"    |
| stage                         | scene                                       | (unsure)                                                            |
| whisper                       | hvisk (verb), hvisking (noun)               | button "Hvisk"; permission name "Hvisking"                          |
| Push-to-talk                  | Push-to-talk                                | stays English; "Push-to-talk-tast"                                  |
| voice activity                | stemmeaktivitet                             |                                                                     |
| mute                          | slå av mikrofonen; state "mikrofon av"      | media/chat mute = "slå av lyden"; local = "demp"                    |
| deafen                        | slå av lyden; state "lyd av"                | "lyd slått av av serveren"                                          |
| friend                        | venn (pl. venner)                           |                                                                     |
| friend request                | venneforespørsel                            |                                                                     |
| direct message                | direktemelding                              |                                                                     |
| private message               | privat melding                              |                                                                     |
| message                       | melding                                     |                                                                     |
| edited                        | redigert                                    | marker on an edited chat message                                    |
| Message deleted               | Melding slettet                             |                                                                     |
| notification                  | varsel (pl. varsler)                        | not "notifikasjon"                                                  |
| settings                      | innstillinger                               |                                                                     |
| profile                       | profil                                      |                                                                     |
| avatar                        | profilbilde                                 | "avatar" only where it means the figure itself                      |
| badge                         | merke                                       | "Beta" badge stays                                                  |
| overlay                       | overlegg                                    | "overlegg i spillet"                                                |
| join                          | bli med (button); "gå inn i" for channels   |                                                                     |
| leave                         | forlat                                      |                                                                     |
| connect                       | koble til; state "tilkoblet"                |                                                                     |
| disconnect                    | koble fra; state "frakoblet"                |                                                                     |
| certificate                   | sertifikat                                  |                                                                     |
| ban                           | utesteng; noun "utestengelse"               |                                                                     |
| kick                          | kast ut                                     | not "spark"                                                         |
| move                          | flytt                                       |                                                                     |
| comment                       | kommentar                                   |                                                                     |
| nickname                      | kallenavn                                   |                                                                     |
| username                      | brukernavn                                  |                                                                     |
| register                      | registrer; state "registrert"               |                                                                     |
| admin                         | administrator; short "admin" ok in badges   |                                                                     |
| permission                    | tillatelse                                  | not "rettighet"                                                     |
| invite                        | inviter (verb), invitasjon (noun)           |                                                                     |
| tray                          | systemstatusfelt                            | "minimer til systemstatusfeltet"                                    |
| pin                           | fest; state "festet"                        | unpin = "løsne"                                                     |
| pin (version)                 | lås; state "låst"                           | unpin = "lås opp"                                                   |
| reaction                      | reaksjon                                    |                                                                     |
| emoji                         | emoji                                       |                                                                     |
| file                          | fil                                         |                                                                     |
| upload                        | last opp (verb), opplasting (noun)          | "opplastingsgrense"                                                 |
| stream                        | strøm (noun), strømme (verb)                |                                                                     |
| viewer                        | seer (pl. seere); image viewer "bildeviser" |                                                                     |
| live                          | Direkte                                     | badge, as on NRK/TV 2                                               |
| chat                          | chat                                        | loanword is normal                                                  |
| mention                       | omtale                                      | "Omtaler deg"                                                       |
| activity                      | aktivitet                                   |                                                                     |
| follow                        | følg; "følger"                              |                                                                     |
| repository                    | kilde (pl. kilder)                          | (unsure)                                                            |
| install                       | installer; state "installert"               |                                                                     |
| update                        | oppdater (verb), oppdatering (noun)         |                                                                     |
| volume                        | volum                                       |                                                                     |
| microphone                    | mikrofon                                    |                                                                     |
| speaker                       | høyttaler (device); taler (person speaking) |                                                                     |
| headphones                    | hodetelefoner                               |                                                                     |
| noise suppression             | støydemping                                 |                                                                     |
| echo cancellation             | ekkokansellering                            | (unsure)                                                            |
| push to mute                  | Push-to-mute                                | like Push-to-talk; (unsure)                                         |
| hotkey                        | hurtigtast                                  |                                                                     |
| shortcut                      | snarvei                                     |                                                                     |
| theme                         | tema                                        |                                                                     |
| dark                          | mørkt                                       | theme                                                               |
| light                         | lyst                                        | theme                                                               |
| tip                           | tips (pl. tips)                             |                                                                     |
| wizard                        | veiviser                                    |                                                                     |
| import                        | importer                                    |                                                                     |
| link                          | lenke                                       | channels linked = "koblet sammen"                                   |
| favourite / favorite          | favoritt (pl. favoritter)                   |                                                                     |
| unmute                        | slå på mikrofonen                           |                                                                     |
| mute for me (local)           | demp for meg                                |                                                                     |
| quotation marks               | «…»                                         | all quotes                                                          |
| voice (mode, channel, server) | tale                                        | "taleserver", "Forlat tale"; a person's voice = "stemme"            |
| author (plugin)               | utgiver                                     | "utgivernøkkel" for author key                                      |
| relay                         | relé                                        |                                                                     |
| codec                         | kodek (pl. kodeker)                         |                                                                     |
| preset                        | mal (pl. maler)                             | settings presets; "forhåndsinnstilling" is too long for the sidebar |

### Nederlands (nl)

Register: informal "je/jij/jouw" everywhere (never "u/uw"). Buttons: infinitive verb, verb last ("Deelnemen", "Opslaan", "Vriend toevoegen").

| English              | Dutch                  | Note                                                                                  |
| -------------------- | ---------------------- | ------------------------------------------------------------------------------------- |
| channel              | kanaal                 |                                                                                       |
| sub-channel          | subkanaal              |                                                                                       |
| server               | server                 |                                                                                       |
| server browser       | serverbrowser          |                                                                                       |
| screen share         | schermdeling           | verb: "scherm delen"                                                                  |
| share your screen    | je scherm delen        |                                                                                       |
| camera               | camera                 |                                                                                       |
| watch party          | watchparty             | not "kijkfeest" (unsure)                                                              |
| player               | speler                 | "videospeler", "minispeler"; never "player"                                           |
| playlist             | afspeellijst           |                                                                                       |
| plugin               | plug-in                | plural "plug-ins"; not "plugin"                                                       |
| stage                | podium                 | (unsure)                                                                              |
| whisper              | fluisteren             | noun/verb                                                                             |
| Push-to-talk         | Push-to-talk           | key: "push-to-talk-toets"                                                             |
| voice activity       | spraakactivering       | as talk mode; "spraakactiviteit" only for events                                      |
| mute                 | dempen                 | state: "gedempt"                                                                      |
| deafen               | doof zetten            | state: "doof gezet"; toggle "Doof zetten / opheffen" (unsure)                         |
| friend               | vriend                 |                                                                                       |
| friend request       | vriendschapsverzoek    |                                                                                       |
| direct message       | privébericht           | same as private message                                                               |
| private message      | privébericht           |                                                                                       |
| message              | bericht                |                                                                                       |
| edited               | bewerkt                | the marker on an edited chat message, in brackets                                     |
| Message deleted      | Bericht verwijderd     | placeholder left by a deleted chat message; never "unsent"                            |
| notification         | melding                |                                                                                       |
| settings             | instellingen           |                                                                                       |
| profile              | profiel                |                                                                                       |
| avatar               | avatar                 |                                                                                       |
| badge                | badge                  | "de badge"                                                                            |
| overlay              | overlay                | "in-game-overlay"                                                                     |
| join                 | deelnemen              | not "meedoen"/"binnengaan"; Enter permission name "Betreden"                          |
| leave                | verlaten               |                                                                                       |
| connect              | verbinden              | state: "verbonden"                                                                    |
| disconnect           | verbinding verbreken   | state: "niet verbonden"; short button "Verbreken"                                     |
| certificate          | certificaat            |                                                                                       |
| ban                  | verbannen              | noun "ban"; "Ban opheffen" = unban; not "bannen" (Discord nl)                         |
| kick                 | van server verwijderen | menu + permission name "Van server verwijderen"; dialog button "Verwijderen" (unsure) |
| move                 | verplaatsen            |                                                                                       |
| comment              | opmerking              | user comment; not "reactie"                                                           |
| nickname             | bijnaam                |                                                                                       |
| username             | gebruikersnaam         |                                                                                       |
| register             | registreren            |                                                                                       |
| admin                | beheer                 | person: "beheerder"                                                                   |
| permission           | recht                  | plural "rechten"; plugin permissions too, not "toestemmingen/machtigingen"            |
| invite               | uitnodiging            | verb "uitnodigen"                                                                     |
| tray                 | systeemvak             |                                                                                       |
| pin                  | vastzetten             | state "vastgezet"                                                                     |
| reaction             | reactie                |                                                                                       |
| emoji                | emoji                  |                                                                                       |
| file                 | bestand                |                                                                                       |
| upload               | uploaden               | noun "upload"                                                                         |
| stream               | stream                 |                                                                                       |
| viewer               | kijker                 | image viewer: "afbeeldingsviewer"                                                     |
| live                 | Live                   | badge stays English (glossary)                                                        |
| chat                 | chat                   |                                                                                       |
| mention              | vermelding             | verb "vermelden"                                                                      |
| activity             | activiteit             |                                                                                       |
| follow               | volgen                 | state "Gevolgd"                                                                       |
| unfollow             | niet meer volgen       | not "ontvolgen"                                                                       |
| repository           | repository             | (unsure)                                                                              |
| install              | installeren            |                                                                                       |
| update               | bijwerken              | noun "update"; not "updaten"                                                          |
| volume               | volume                 |                                                                                       |
| microphone           | microfoon              |                                                                                       |
| speaker              | luidspreker            | person talking: "spreker"                                                             |
| headphones           | koptelefoon            |                                                                                       |
| noise suppression    | ruisonderdrukking      |                                                                                       |
| echo cancellation    | echo-onderdrukking     |                                                                                       |
| push to mute         | push-to-mute           | (unsure)                                                                              |
| hotkey               | sneltoets              |                                                                                       |
| shortcut             | sneltoets              |                                                                                       |
| theme                | thema                  |                                                                                       |
| dark                 | donker                 |                                                                                       |
| light                | licht                  |                                                                                       |
| tip                  | tip                    |                                                                                       |
| wizard               | installatiewizard      |                                                                                       |
| import               | importeren             |                                                                                       |
| link                 | link                   | channel links: "koppelingen"                                                          |
| favourite / favorite | favoriet               |                                                                                       |
| voice                | spraak                 | "spraakkanaal", "spraakinstellingen"; not "voice(chat)"                               |
| full screen          | volledig scherm        | not "fullscreen"                                                                      |
| skip links           | skiplinks              | a11y jargon (unsure)                                                                  |
| modifier key         | modificatietoets       | (unsure)                                                                              |
| pop out              | apart venster          | not "losmaken" (= unpin) (unsure)                                                     |
| send / sent          | verzenden / verzonden  | not "versturen/verstuurd"                                                             |
| Not now              | Niet nu                | not "Nu niet"                                                                         |
| quotes               | “…”                    | straight apostrophe in plurals: camera's                                              |

### Polski (pl)

Register: informal "ty" (verbs in 2nd person singular: "możesz", "dołącz"); pronouns lower case mid-sentence ("twój", "cię", "tobie"), as Windows/Android/Discord do, never "Pan/Pani"; prefer "Nie możesz …" over impersonal "Nie można …" where English says "you"; gendered forms written "(-a)" ("wyciszony(-a)", "zaprosił(-a)"); 2nd-person past verbs "(-aś)" ("zablokowałeś(-aś)"). Quotes „…”, dash "–", ellipsis "…", menu paths with "→". Buttons: imperative, 2nd person singular ("Zapisz", "Dołącz", "Zainstaluj"), not the infinitive; permission names and steps use the verbal noun ("Banowanie", "Instalacja").

| English              | Polish                                                 | Note                                                                                                         |
| -------------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------ |
| channel              | kanał                                                  |                                                                                                              |
| sub-channel          | podkanał                                               |                                                                                                              |
| server               | serwer                                                 |                                                                                                              |
| server browser       | przeglądarka serwerów                                  |                                                                                                              |
| screen share         | udostępnianie ekranu                                   |                                                                                                              |
| share your screen    | Udostępnij ekran                                       | drop "swój"                                                                                                  |
| camera               | kamera                                                 |                                                                                                              |
| watch party          | wspólne oglądanie                                      |                                                                                                              |
| player               | odtwarzacz                                             |                                                                                                              |
| playlist             | playlista                                              |                                                                                                              |
| plugin               | wtyczka                                                |                                                                                                              |
| stage                | scena                                                  | (unsure)                                                                                                     |
| whisper              | szept (noun), szeptanie (permission), szepnij (button) |                                                                                                              |
| Push-to-talk         | Push-to-talk                                           | stays English; "klawisz Push-to-talk"                                                                        |
| voice activity       | aktywacja głosem                                       | talk mode; "aktywność głosowa" only for the event                                                            |
| mute                 | wycisz / wyciszony(-a)                                 |                                                                                                              |
| deafen               | ogłusz / ogłuszony(-a)                                 | as Mumble PL; hotkey "Ogłusz / cofnij ogłuszenie" (unsure)                                                   |
| friend               | znajomy / znajomi                                      |                                                                                                              |
| friend request       | zaproszenie do znajomych                               |                                                                                                              |
| direct message       | wiadomość prywatna                                     | same as private message                                                                                      |
| private message      | wiadomość prywatna                                     |                                                                                                              |
| message              | wiadomość                                              |                                                                                                              |
| edited               | edytowano                                              | the marker on an edited chat message, in brackets                                                            |
| Message deleted      | Wiadomość usunięta                                     | placeholder left by a deleted chat message; never "unsent"                                                   |
| notification         | powiadomienie                                          |                                                                                                              |
| settings             | ustawienia                                             |                                                                                                              |
| profile              | profil                                                 |                                                                                                              |
| avatar               | awatar                                                 |                                                                                                              |
| badge                | odznaka                                                |                                                                                                              |
| overlay              | nakładka                                               |                                                                                                              |
| join                 | dołącz                                                 |                                                                                                              |
| leave                | opuść                                                  | "Leave voice" → "Opuść kanał głosowy", not "Opuść głos"                                                      |
| connect              | połącz / połączono                                     |                                                                                                              |
| disconnect           | rozłącz / rozłączono                                   |                                                                                                              |
| certificate          | certyfikat                                             |                                                                                                              |
| ban                  | zbanuj / ban / banowanie                               |                                                                                                              |
| kick                 | wyrzuć / wyrzucanie                                    |                                                                                                              |
| move                 | przenieś                                               |                                                                                                              |
| comment              | komentarz                                              |                                                                                                              |
| nickname             | pseudonim                                              |                                                                                                              |
| username             | nazwa użytkownika                                      |                                                                                                              |
| register             | zarejestruj / zarejestrowany(-a)                       |                                                                                                              |
| admin                | administrator                                          | "Admin" only as short menu label                                                                             |
| permission           | uprawnienie                                            |                                                                                                              |
| invite               | zaproszenie / zaproś                                   |                                                                                                              |
| tray                 | zasobnik systemowy                                     |                                                                                                              |
| pin                  | przypnij / przypięte                                   |                                                                                                              |
| ping                 | ping                                                   |                                                                                                              |
| reaction             | reakcja                                                |                                                                                                              |
| emoji                | emoji                                                  |                                                                                                              |
| file                 | plik                                                   |                                                                                                              |
| upload               | wysyłanie / prześlij                                   |                                                                                                              |
| stream               | transmisja                                             | (unsure)                                                                                                     |
| viewer               | widz / widzowie                                        | not "oglądający"                                                                                             |
| live                 | na żywo                                                |                                                                                                              |
| chat                 | czat                                                   |                                                                                                              |
| mention              | wzmianka                                               |                                                                                                              |
| activity             | aktywność                                              |                                                                                                              |
| follow               | obserwuj                                               | not "Śledź"                                                                                                  |
| repository           | repozytorium                                           |                                                                                                              |
| install              | zainstaluj / instalacja                                |                                                                                                              |
| update               | aktualizacja / zaktualizuj                             | button "Zaktualizuj", not "Aktualizuj"                                                                       |
| volume               | głośność                                               |                                                                                                              |
| microphone           | mikrofon                                               |                                                                                                              |
| speaker (device)     | głośniki                                               |                                                                                                              |
| speaker (person)     | mówca                                                  |                                                                                                              |
| headphones           | słuchawki                                              |                                                                                                              |
| noise suppression    | tłumienie szumów                                       | not "redukcja szumów", "odszumianie"                                                                         |
| echo cancellation    | usuwanie echa                                          |                                                                                                              |
| push to mute         | Push-to-mute                                           | stays English like Push-to-talk (unsure)                                                                     |
| hotkey               | skrót klawiszowy                                       |                                                                                                              |
| shortcut             | skrót klawiszowy                                       | short form "skrót"                                                                                           |
| theme                | motyw                                                  |                                                                                                              |
| dark                 | ciemny                                                 |                                                                                                              |
| light (theme)        | jasny                                                  | other senses by context ("lekki", "słaby")                                                                   |
| tip                  | wskazówka                                              |                                                                                                              |
| wizard               | kreator                                                |                                                                                                              |
| import               | importuj / import                                      |                                                                                                              |
| link                 | link                                                   | "links" between channels = "połączenia"                                                                      |
| favourite / favorite | ulubione                                               | "Dodaj do ulubionych"                                                                                        |
| Mumcord              | Mumcord                                                | declined as a masculine noun: Mumcorda, Mumcordowi, Mumcordem, w Mumcordzie; nominative/accusative "Mumcord" |
| preset               | preset / presety                                       | loanword, as in settings; not "ustawienia wstępne" (unsure)                                                  |
| system keychain      | systemowy magazyn kluczy                               | chip "Magazyn kluczy"; not "pęk kluczy", "brelok" (unsure)                                                   |
| secure storage       | bezpieczny magazyn systemu                             |                                                                                                              |
| online / offline     | online / offline                                       | kept as in Polish apps                                                                                       |
| relay                | przekaźnik                                             |                                                                                                              |

### Português (pt)

Register: European Portuguese (pt-PT, post-1990 spelling: ecrã, ficheiro, utilizador, guardar, definições, câmara, partilhar, registar); informal "tu" everywhere (teu/tua, imperative "Entra", "Escolhe"), no "você"/"o seu"/"pode" forms. Buttons: infinitive verb ("Guardar", "Entrar", "Instalar").

| English                     | Portuguese                         | Note                                                                                                       |
| --------------------------- | ---------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| channel                     | canal                              |                                                                                                            |
| sub-channel                 | subcanal                           |                                                                                                            |
| server                      | servidor                           |                                                                                                            |
| server browser              | navegador de servidores            | (unsure)                                                                                                   |
| screen share                | partilha de ecrã                   |                                                                                                            |
| share your screen           | partilhar o teu ecrã               | not "o seu"                                                                                                |
| camera                      | câmara                             | pt-PT spelling                                                                                             |
| watch party                 | sessão de visualização             | not English "watch party" (unsure)                                                                         |
| player                      | leitor                             |                                                                                                            |
| playlist                    | lista de reprodução                | short "lista" only in tight tabs                                                                           |
| plugin                      | plugin                             | loanword is the normal word                                                                                |
| stage                       | palco                              |                                                                                                            |
| whisper                     | sussurrar / sussurro               |                                                                                                            |
| Push-to-talk                | Push-to-talk                       | stays English; not "premir para falar"                                                                     |
| voice activity              | atividade de voz                   |                                                                                                            |
| mute                        | silenciar / silenciado             | not "sem microfone"                                                                                        |
| deafen                      | desativar áudio / áudio desativado | not "ensurdecer" (unsure)                                                                                  |
| friend                      | amigo                              |                                                                                                            |
| friend request              | pedido de amizade                  |                                                                                                            |
| direct message              | mensagem direta                    |                                                                                                            |
| private message             | mensagem privada                   |                                                                                                            |
| message                     | mensagem                           |                                                                                                            |
| edited                      | editada                            | the marker on an edited chat message, in brackets                                                          |
| Message deleted             | Mensagem eliminada                 | placeholder left by a deleted chat message; never "unsent"                                                 |
| notification                | notificação                        |                                                                                                            |
| settings                    | definições                         |                                                                                                            |
| profile                     | perfil                             |                                                                                                            |
| avatar                      | avatar                             |                                                                                                            |
| badge                       | distintivo                         | (unsure)                                                                                                   |
| overlay                     | sobreposição                       | not "overlay"                                                                                              |
| join                        | entrar                             | not "participar"                                                                                           |
| leave                       | sair                               |                                                                                                            |
| connect                     | ligar / ligado                     | not "conectar"                                                                                             |
| disconnect                  | desligar / desligado               |                                                                                                            |
| certificate                 | certificado                        |                                                                                                            |
| ban                         | banir / banimento                  |                                                                                                            |
| kick                        | expulsar                           |                                                                                                            |
| move                        | mover                              | not "deslocar"                                                                                             |
| comment                     | comentário                         |                                                                                                            |
| nickname                    | alcunha                            |                                                                                                            |
| username                    | nome de utilizador                 |                                                                                                            |
| register                    | registar / registado               |                                                                                                            |
| admin                       | administração / administrador      | translate the "Admin" menu too                                                                             |
| permission                  | permissão                          |                                                                                                            |
| invite                      | convite / convidar                 |                                                                                                            |
| tray                        | área de notificação                | Windows pt-PT term; not "bandeja"                                                                          |
| pin                         | afixar / afixado                   | pinned messages/channels; not "fixar"                                                                      |
| pin version                 | fixar a versão                     | version pinning only (unsure)                                                                              |
| reaction                    | reação                             |                                                                                                            |
| emoji                       | emoji                              |                                                                                                            |
| file                        | ficheiro                           |                                                                                                            |
| upload                      | envio / enviar                     | not "upload"                                                                                               |
| stream                      | transmissão                        | not "fluxo"                                                                                                |
| viewer                      | espetador                          | image viewer = "visualizador"                                                                              |
| live                        | em direto                          |                                                                                                            |
| chat                        | chat                               |                                                                                                            |
| mention                     | menção / mencionar                 |                                                                                                            |
| activity                    | atividade                          |                                                                                                            |
| follow                      | seguir                             |                                                                                                            |
| repository                  | repositório                        |                                                                                                            |
| install                     | instalar                           |                                                                                                            |
| update                      | atualizar / atualização            |                                                                                                            |
| volume                      | volume                             |                                                                                                            |
| microphone                  | microfone                          |                                                                                                            |
| speaker                     | altifalantes                       | device; a person speaking = "orador"; not "colunas"                                                        |
| headphones                  | auscultadores                      |                                                                                                            |
| noise suppression           | supressão de ruído                 |                                                                                                            |
| echo cancellation           | cancelamento de eco                |                                                                                                            |
| push to mute                | premir para silenciar              |                                                                                                            |
| hotkey                      | atalho                             |                                                                                                            |
| shortcut                    | atalho                             |                                                                                                            |
| theme                       | tema                               |                                                                                                            |
| dark                        | escuro                             |                                                                                                            |
| light                       | claro                              | theme only; intensity = "leve"                                                                             |
| tip                         | dica                               |                                                                                                            |
| wizard                      | assistente                         |                                                                                                            |
| import                      | importar                           |                                                                                                            |
| link                        | ligação                            | Firefox pt-PT; not "link"                                                                                  |
| favourite / favorite        | favorito                           |                                                                                                            |
| password                    | palavra-passe                      |                                                                                                            |
| save                        | guardar                            |                                                                                                            |
| user                        | utilizador                         |                                                                                                            |
| relay                       | retransmissor                      | masculine noun everywhere ("via retransmissor", "o retransmissor"); not "retransmissão" / "relay" (unsure) |
| online / offline (presence) | online / offline                   | loanwords, also in counts ("{{count}} online"); "ligado" only for connections                              |
| encrypted                   | cifrado                            | not "encriptado"                                                                                           |
| quotes                      | « »                                | for UI names and quoted text; no "…" or “…”                                                                |
| Push-to-talk                | (casing)                           | capital only at sentence start; "o push-to-talk" mid-sentence                                              |

### Română (ro)

Register: informal "tu" (2nd person singular: "poți", "îți", "ești"), never "dumneavoastră" or plural "-ți" forms ("Folosiți", "Reporniți"); diacritics ș/ț with comma below. Buttons: imperative 2nd person singular ("Salvează", "Intră", "Mută"), reflexive "-te" when the user themself acts ("Conectează-te", "Deconectează-te", "Înregistrează-te").

| English              | Romanian                                                                                  | Note                                                                                                                            |
| -------------------- | ----------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| channel              | canal (pl. canale)                                                                        |                                                                                                                                 |
| sub-channel          | subcanal                                                                                  |                                                                                                                                 |
| server               | server (pl. servere)                                                                      |                                                                                                                                 |
| server browser       | lista de servere                                                                          | (unsure) no strings yet                                                                                                         |
| screen share         | partajare de ecran                                                                        | "partajarea ecranului" in sentences                                                                                             |
| share your screen    | Partajează-ți ecranul                                                                     | not "Partajează ecranul tău"                                                                                                    |
| camera               | cameră                                                                                    |                                                                                                                                 |
| watch party          | vizionare comună                                                                          | "Urmăriți împreună" → "Vizionare comună" / "Urmărește împreună"                                                                 |
| player               | player                                                                                    | loanword, as in Romanian media apps                                                                                             |
| playlist             | playlist                                                                                  | not shortened "Listă"                                                                                                           |
| plugin               | plugin (pl. pluginuri)                                                                    |                                                                                                                                 |
| stage                | scenă                                                                                     | no strings yet                                                                                                                  |
| whisper              | șoaptă (noun), șoptește (verb)                                                            | not "Șoptit"/"Șoptire"                                                                                                          |
| Push-to-talk         | Push-to-talk                                                                              | stays English (glossary)                                                                                                        |
| voice activity       | activitate vocală                                                                         |                                                                                                                                 |
| mute                 | Oprește microfonul / microfon oprit (self); Dezactivează sunetul (others, chats, plugins) | (unsure) not "Fără sunet", "dezactivată"                                                                                        |
| deafen               | Oprește sunetul / sunet oprit                                                             | server: "Oprește sunetul pe server", not "Asurzește" (unsure)                                                                   |
| friend               | prieten                                                                                   |                                                                                                                                 |
| friend request       | cerere de prietenie                                                                       | no strings yet                                                                                                                  |
| direct message       | mesaj direct                                                                              | no strings yet                                                                                                                  |
| private message      | mesaj privat                                                                              |                                                                                                                                 |
| message              | mesaj                                                                                     |                                                                                                                                 |
| edited               | editat                                                                                    | the marker on an edited chat message, in brackets                                                                               |
| Message deleted      | Mesaj șters                                                                               | placeholder left by a deleted chat message; never "unsent"                                                                      |
| notification         | notificare                                                                                |                                                                                                                                 |
| settings             | setări                                                                                    |                                                                                                                                 |
| profile              | profil                                                                                    |                                                                                                                                 |
| avatar               | avatar                                                                                    |                                                                                                                                 |
| badge                | insignă                                                                                   |                                                                                                                                 |
| overlay              | suprapunere                                                                               | (unsure) not "Overlay"/"overlay-ul"                                                                                             |
| join                 | Intră                                                                                     | not "Alătură-te"/"Intra"; permission noun "Intrare"                                                                             |
| leave                | Părăsește                                                                                 | "Ieși din" for views/full screen                                                                                                |
| connect              | Conectează-te / conectat                                                                  |                                                                                                                                 |
| disconnect           | Deconectează-te / deconectat                                                              |                                                                                                                                 |
| certificate          | certificat                                                                                |                                                                                                                                 |
| ban                  | Interzice (verb), interdicție (noun)                                                      | not "Banare"; permission "Interzicere"                                                                                          |
| kick                 | Dă afară (verb), dare afară (permission)                                                  | (unsure) not "Eliminare", "Dat afară"                                                                                           |
| move                 | Mută                                                                                      |                                                                                                                                 |
| comment              | comentariu                                                                                |                                                                                                                                 |
| nickname             | poreclă                                                                                   | no strings yet                                                                                                                  |
| username             | nume de utilizator                                                                        | no strings yet                                                                                                                  |
| register             | Înregistrează-te / înregistrat                                                            | "Auto-înregistrare" for Register self                                                                                           |
| admin                | admin                                                                                     | "administrare" for administration                                                                                               |
| permission           | permisiune                                                                                |                                                                                                                                 |
| invite               | invitație (noun), Invită (verb)                                                           |                                                                                                                                 |
| tray                 | zona de notificare                                                                        | not "tray" (Windows RO term)                                                                                                    |
| pin                  | Fixează / fixat                                                                           |                                                                                                                                 |
| reaction             | reacție                                                                                   | no strings yet                                                                                                                  |
| emoji                | emoji                                                                                     | no strings yet                                                                                                                  |
| file                 | fișier                                                                                    |                                                                                                                                 |
| upload               | încărcare                                                                                 |                                                                                                                                 |
| stream               | transmisiune                                                                              | (unsure) not "flux"                                                                                                             |
| viewer               | spectator                                                                                 | image viewer: "vizualizator"                                                                                                    |
| live                 | În direct                                                                                 | (unsure) Romanian TV often shows "LIVE"                                                                                         |
| chat                 | chat                                                                                      |                                                                                                                                 |
| mention              | mențiune                                                                                  |                                                                                                                                 |
| activity             | activitate                                                                                |                                                                                                                                 |
| follow               | Urmărește                                                                                 |                                                                                                                                 |
| repository           | depozit                                                                                   |                                                                                                                                 |
| keychain             | depozitul de chei al sistemului                                                           | chip label "Depozit de chei"; (unsure) macOS RO says "Portchei"                                                                 |
| relay                | releu (pl. relee)                                                                         | never "relay"/"relay-ul"                                                                                                        |
| end-to-end encrypted | criptat integral                                                                          | as in WhatsApp RO; no "end-to-end" left                                                                                         |
| install              | Instalează / instalare                                                                    |                                                                                                                                 |
| update               | actualizare (noun), Actualizează (verb)                                                   |                                                                                                                                 |
| volume               | volum                                                                                     |                                                                                                                                 |
| microphone           | microfon                                                                                  |                                                                                                                                 |
| speaker              | difuzor (device), vorbitor (person)                                                       | two senses                                                                                                                      |
| headphones           | căști                                                                                     |                                                                                                                                 |
| noise suppression    | suprimarea zgomotului                                                                     | not "eliminarea"                                                                                                                |
| echo cancellation    | anularea ecoului                                                                          |                                                                                                                                 |
| push to mute         | Push-to-mute                                                                              | (unsure) no strings yet                                                                                                         |
| hotkey               | comandă rapidă                                                                            | same as shortcut; not "scurtătură"                                                                                              |
| shortcut             | comandă rapidă                                                                            |                                                                                                                                 |
| theme                | temă                                                                                      |                                                                                                                                 |
| dark                 | întunecat / întunecată                                                                    |                                                                                                                                 |
| light                | luminos / luminoasă (theme)                                                               | "ușor"/"slab" for intensity levels                                                                                              |
| tip                  | sfat                                                                                      |                                                                                                                                 |
| wizard               | asistent de configurare                                                                   |                                                                                                                                 |
| import               | Importă                                                                                   |                                                                                                                                 |
| link                 | link                                                                                      | channel linking (Mumble): "legătură"                                                                                            |
| favourite / favorite | favorit (pl. favorite)                                                                    |                                                                                                                                 |
| off (state)          | oprit / dezactivat                                                                        | "dezactivat" for features, "oprit" for mic/sound                                                                                |
| numbers ≥ 20         | {{count}} de …                                                                            | plural `_other` covers 20+ and takes "de"; `_few` (0, 2–19) never does; non-plural count strings rephrased as "Noun: {{count}}" |

### Slovenčina (sk)

Register: informal "ty" everywhere (tvoj, si, použi); never formal "váš/vaše/Používajte". Buttons: infinitive verb ("Pripojiť sa", "Uložiť", "Presunúť"), as in Windows/Android SK.

Gender: never masculine-only for the user or a named person. Prefer gender-neutral wording ("Nemáš pripojenie", "potom môžeš …", "Používateľ {{name}} je …"); where a past-tense verb is unavoidable, write "(a)" ("si pridal(a)", "{{name}} sa pripojil(a)"). (unsure)

Quotes: „…“. Ellipsis: "…".

| English                               | Slovak                                       | Note                                                                                                          |
| ------------------------------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| channel                               | kanál                                        |                                                                                                               |
| sub-channel                           | podkanál                                     |                                                                                                               |
| server                                | server                                       |                                                                                                               |
| server browser                        | prehliadač serverov                          |                                                                                                               |
| screen share                          | zdieľanie obrazovky                          |                                                                                                               |
| share your screen                     | Zdieľať obrazovku                            | drop "vlastnú"                                                                                                |
| camera                                | kamera                                       |                                                                                                               |
| watch party                           | spoločné sledovanie                          |                                                                                                               |
| player                                | prehrávač                                    |                                                                                                               |
| playlist                              | playlist                                     | not "zoznam" alone; YouTube/Spotify SK use "playlist"                                                         |
| plugin                                | doplnok                                      | not "plugin" in text                                                                                          |
| game plugin (Mumble positional audio) | herný doplnok                                | keep "herný" so it differs from Mumcord doplnky (unsure)                                                      |
| stage                                 | pódium                                       | (unsure)                                                                                                      |
| whisper                               | šepkať (verb) / šepkanie (noun)              | not "šepot"                                                                                                   |
| Push-to-talk                          | Push-to-talk                                 | always with hyphens; capital P only at the start of a sentence or label, "push-to-talk" mid-sentence          |
| voice activity                        | hlasová aktivita                             |                                                                                                               |
| mute                                  | stlmiť mikrofón / stlmený mikrofón           | short "Stlmiť" where the mic is obvious                                                                       |
| deafen                                | stlmiť zvuk / stlmený zvuk                   | also "Server deafen" → "Stlmiť zvuk na serveri", not "ohlušiť"                                                |
| friend                                | priateľ                                      |                                                                                                               |
| friend request                        | žiadosť o priateľstvo                        |                                                                                                               |
| direct message                        | súkromná správa                              |                                                                                                               |
| private message                       | súkromná správa                              |                                                                                                               |
| message                               | správa                                       |                                                                                                               |
| edited                                | upravené                                     | the marker on an edited chat message, in brackets                                                             |
| Message deleted                       | Správa odstránená                            | placeholder left by a deleted chat message; never "unsent"                                                    |
| notification                          | upozornenie                                  | not "oznámenie" (Android SK)                                                                                  |
| settings                              | nastavenia                                   |                                                                                                               |
| profile                               | profil                                       |                                                                                                               |
| avatar                                | avatar                                       |                                                                                                               |
| badge                                 | odznak                                       |                                                                                                               |
| overlay                               | prekrytie                                    | not "overlay"; Xbox Game Bar SK (unsure)                                                                      |
| join                                  | pripojiť sa                                  | perm "Enter" stays "Vstúpiť"                                                                                  |
| leave                                 | opustiť                                      |                                                                                                               |
| connect                               | pripojiť                                     |                                                                                                               |
| disconnect                            | odpojiť                                      |                                                                                                               |
| certificate                           | certifikát                                   |                                                                                                               |
| ban                                   | zakázať prístup / zákaz                      | short button "Zakázať"; list "Zákazy", not "Bany"/"Zabanovať"; "zablokovať" is for block (unsure)             |
| kick                                  | vyhodiť                                      |                                                                                                               |
| move                                  | presunúť                                     |                                                                                                               |
| comment                               | komentár                                     |                                                                                                               |
| nickname                              | prezývka                                     |                                                                                                               |
| username                              | používateľské meno                           |                                                                                                               |
| register                              | registrovať                                  |                                                                                                               |
| admin                                 | správca (person) / Správa (menu, section)    | not "Admin"                                                                                                   |
| permission                            | oprávnenie                                   | not "povolenie"                                                                                               |
| invite                                | pozvánka / pozvať                            |                                                                                                               |
| tray                                  | systémová lišta                              | short "lišta" (unsure)                                                                                        |
| pin                                   | pripnúť                                      |                                                                                                               |
| reaction                              | reakcia                                      |                                                                                                               |
| emoji                                 | emoji                                        |                                                                                                               |
| file                                  | súbor                                        |                                                                                                               |
| upload                                | odosielanie                                  | not "upload"                                                                                                  |
| stream                                | stream                                       | YouTube SK usage                                                                                              |
| viewer                                | divák                                        | image viewer = "prehliadač"                                                                                   |
| live                                  | Naživo                                       |                                                                                                               |
| chat                                  | chat                                         |                                                                                                               |
| mention                               | zmienka / spomenúť                           |                                                                                                               |
| activity                              | aktivita                                     |                                                                                                               |
| follow                                | sledovať                                     |                                                                                                               |
| repository                            | repozitár                                    |                                                                                                               |
| install                               | nainštalovať                                 | step noun "Inštalácia"                                                                                        |
| update                                | aktualizovať / aktualizácia                  |                                                                                                               |
| volume                                | hlasitosť                                    |                                                                                                               |
| microphone                            | mikrofón                                     |                                                                                                               |
| speaker                               | reproduktor (device) / rečník (person)       |                                                                                                               |
| headphones                            | slúchadlá                                    |                                                                                                               |
| noise suppression                     | potlačenie šumu                              | not "potlačenie hluku"                                                                                        |
| echo cancellation                     | potlačenie ozveny                            |                                                                                                               |
| push to mute                          | stlmenie stlačením                           | (unsure)                                                                                                      |
| hotkey                                | klávesová skratka                            |                                                                                                               |
| shortcut                              | skratka                                      |                                                                                                               |
| theme                                 | motív                                        | Windows SK                                                                                                    |
| dark                                  | tmavý                                        |                                                                                                               |
| light                                 | svetlý                                       | strength level "Slabé"                                                                                        |
| tip                                   | tip                                          |                                                                                                               |
| wizard                                | sprievodca                                   |                                                                                                               |
| import                                | importovať                                   |                                                                                                               |
| link                                  | odkaz                                        | channel link = "prepojenie"                                                                                   |
| favourite / favorite                  | obľúbené                                     |                                                                                                               |
| ping                                  | ping                                         |                                                                                                               |
| block                                 | zablokovať                                   | kept apart from ban                                                                                           |
| user                                  | používateľ                                   |                                                                                                               |
| relay                                 | relay                                        | stays English; masculine, declined like "server": relayu, relayom, relaye; "bez relayu", "s relayom" (unsure) |
| end-to-end encrypted                  | šifrované end-to-end / end-to-end šifrovanie | not "koncové/koncovo" (unsure)                                                                                |
| warning                               | varovanie                                    | "upozornenie" is reserved for notification                                                                    |
| online / offline                      | online / offline                             | indeclinable                                                                                                  |
| suppressed (server)                   | umlčaný / Zrušiť umlčanie                    | (unsure)                                                                                                      |
| extras (wizard)                       | funkcie navyše                               | avoids clash with doplnok (unsure)                                                                            |

### Slovenščina (sl)

Register: informal "ti" everywhere (tvoj, te, izberi, uporabi); never formal "Vi" (vaš, Uporabite, Izberite, ste). Buttons: 2nd person singular imperative, shortest form ("Shrani", "Pridruži se", "Namesti").

| English              | Slovenian                                 | Note                                                                                                                          |
| -------------------- | ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| channel              | kanal                                     |                                                                                                                               |
| sub-channel          | podkanal                                  |                                                                                                                               |
| server               | strežnik                                  |                                                                                                                               |
| server browser       | brskalnik strežnikov                      |                                                                                                                               |
| screen share         | deljenje zaslona                          |                                                                                                                               |
| share your screen    | deli zaslon                               |                                                                                                                               |
| camera               | kamera                                    |                                                                                                                               |
| watch party          | skupno gledanje                           |                                                                                                                               |
| player               | predvajalnik                              |                                                                                                                               |
| playlist             | seznam predvajanja                        | short tab may be "Seznam"                                                                                                     |
| plugin               | vtičnik                                   |                                                                                                                               |
| stage                | oder                                      |                                                                                                                               |
| whisper              | šepet (noun), šepetaj (verb)              | was mixed šepet/šepetanje/šepni                                                                                               |
| Push-to-talk         | Push-to-talk                              | glossary: keep English; capital P also mid-sentence; "tipka Push-to-talk"                                                     |
| voice activity       | glasovna dejavnost                        | not "aktivnost"                                                                                                               |
| mute                 | utišaj (mikrofon) / utišan                |                                                                                                                               |
| deafen               | izklopi zvok / zvok izklopljen            | not "oglušaj", "gluh"                                                                                                         |
| friend               | prijatelj                                 |                                                                                                                               |
| friend request       | prošnja za prijateljstvo                  |                                                                                                                               |
| direct message       | zasebno sporočilo                         | same as private message                                                                                                       |
| private message      | zasebno sporočilo                         |                                                                                                                               |
| message              | sporočilo                                 |                                                                                                                               |
| edited               | urejeno                                   | the marker on an edited chat message, in brackets                                                                             |
| Message deleted      | Sporočilo je izbrisano                    | placeholder left by a deleted chat message; never "unsent"                                                                    |
| notification         | obvestilo                                 |                                                                                                                               |
| settings             | nastavitve                                |                                                                                                                               |
| profile              | profil                                    |                                                                                                                               |
| avatar               | avatar                                    |                                                                                                                               |
| badge                | značka                                    |                                                                                                                               |
| overlay              | prekrivni sloj                            | not "prekrivanje"                                                                                                             |
| join                 | pridruži se                               |                                                                                                                               |
| leave                | zapusti                                   |                                                                                                                               |
| connect              | poveži (se)                               |                                                                                                                               |
| disconnect           | prekini povezavo                          |                                                                                                                               |
| certificate          | potrdilo                                  | not "certifikat" (as Windows)                                                                                                 |
| ban                  | prepovej dostop / prepoved                | not "izobčenje", "izključiti" (unsure)                                                                                        |
| kick                 | izženi / izgon                            | "Izgni" is a wrong form; not "brcanje" (unsure)                                                                               |
| move                 | premakni                                  |                                                                                                                               |
| comment              | komentar                                  |                                                                                                                               |
| nickname             | vzdevek                                   |                                                                                                                               |
| username             | uporabniško ime                           |                                                                                                                               |
| register             | registriraj se / registriran              |                                                                                                                               |
| admin                | skrbnik                                   | currently left as "Admin" (change)                                                                                            |
| permission           | dovoljenje                                | permission names always infinitives ("Pridružiti se", "Izganjati", "Prepovedati dostop") in admin, servers, pluginPermissions |
| invite               | povabilo (noun), povabi (verb)            |                                                                                                                               |
| tray                 | sistemska vrstica                         |                                                                                                                               |
| pin                  | pripni / pripeto                          |                                                                                                                               |
| reaction             | odziv                                     |                                                                                                                               |
| emoji                | čustvenček                                | (unsure)                                                                                                                      |
| file                 | datoteka                                  |                                                                                                                               |
| upload               | naloži / nalaganje; bandwidth: pošiljanje | not "prenos navzgor"                                                                                                          |
| stream               | prenos                                    | was "tok" (change)                                                                                                            |
| viewer               | gledalec; image viewer: pregledovalnik    |                                                                                                                               |
| live                 | v živo                                    |                                                                                                                               |
| chat                 | klepet                                    |                                                                                                                               |
| mention              | omemba / omeni                            |                                                                                                                               |
| activity             | dejavnost                                 |                                                                                                                               |
| follow               | sledi                                     |                                                                                                                               |
| repository           | skladišče                                 | files mix with "repozitorij" (change)                                                                                         |
| install              | namesti                                   |                                                                                                                               |
| update               | posodobi / posodobitev                    |                                                                                                                               |
| volume               | glasnost                                  |                                                                                                                               |
| microphone           | mikrofon                                  |                                                                                                                               |
| speaker              | zvočnik (device), govorec (person)        |                                                                                                                               |
| headphones           | slušalke                                  |                                                                                                                               |
| noise suppression    | dušenje šuma                              | was mixed with zmanjševanje šuma / odstranjevanje hrupa                                                                       |
| echo cancellation    | odpravljanje odmeva                       |                                                                                                                               |
| push to mute         | pritisni za utišanje                      |                                                                                                                               |
| hotkey               | bližnjica                                 |                                                                                                                               |
| shortcut             | bližnjica                                 |                                                                                                                               |
| theme                | tema                                      |                                                                                                                               |
| dark                 | temna (tema)                              |                                                                                                                               |
| light                | svetla (tema)                             |                                                                                                                               |
| tip                  | namig                                     |                                                                                                                               |
| wizard               | čarovnik                                  |                                                                                                                               |
| import               | uvozi                                     |                                                                                                                               |
| link                 | povezava                                  |                                                                                                                               |
| favourite / favorite | priljubljeno / priljubljeni               |                                                                                                                               |
| controls             | kontrolniki                               | was "kontrole"                                                                                                                |
| relay                | relej (releja, releju)                    | SSKJ has "rele"; "relej" kept as used throughout (unsure)                                                                     |
| online / offline     | povezan / brez povezave                   | not "na spletu"                                                                                                               |
| voice activation     | glasovna aktivacija                       | distinct from voice activity = glasovna dejavnost (unsure)                                                                    |
| quotes               | »…«                                       | not „…“ or "…"                                                                                                                |
| menu path            | v razdelku Nastavitve → …                 | arrow, not ">"                                                                                                                |
| quit                 | zapri                                     |                                                                                                                               |

### Српски (sr)

Serbian is written in **Cyrillic** (the official script; a Latin variant is not offered yet) and in the **ekavian** standard of Serbia (млеко, време, делити, обавештење), never the ijekavian forms of Croatian or Bosnian (вријеме, дијелити, обавијест). Use the vocabulary of Serbian Windows, Android and Google products, not Croatian words: сервер not послужитељ, екран not заслон, подешавања not поставке, сачувај not спреми, тастер and тастатура not типка and типковница, пречица not пречац, налог not рачун, историја not повијест, сертификат not цертификат.

- Register: informal ти everywhere (твој, можеш, изабери, користи); never formal Ви (ваш, можете, изаберите). Buttons: 2nd person singular imperative (Сачувај, Придружи се, Повежи се); permission names and status labels use verbal nouns (Шаптање, Избацивање).
- Past tense about the user or a `{{name}}` takes both genders with "/ла": покренуо/ла, Повезан/а си, Да ли си мислио/ла. Prefer wording that avoids gender where it reads naturally (Покренуо/ла: {{наме}} or a noun phrase).
- Latin script stays for product and service names, the terms under "Words that stay in English", key names (Ctrl, Shift, Enter, Esc, Tab), unit symbols (ms, fps, kbit/s, MB), file and command names (`.mumble_plugin`, `/roll`, `net.http`) and the English menu paths of macOS, which has no Serbian UI. A Serbian case ending on a Latin name is attached with a hyphen in Cyrillic: Mumcord-а, Mumble-у, GitHub-у, FreeBSD-у.
- The feature badge "Beta" is written "Бета", in Cyrillic like Bulgarian.
- Plurals: `_one` (1, 21, 31 …), `_few` (2–4, 22–24 …) and `_other` (0, 5–20, 25 …), the same rule as Croatian; write `{{count}}` in every form: {{цоунт}} порука / {{цоунт}} поруке / {{цоунт}} порука, {{цоунт}} канал / {{цоунт}} канала / {{цоунт}} канала.
- Quotation marks „…“; a menu path keeps the names in the nominative: у Подешавања → Приватност.

| English                       | Serbian                                                       | Note                                                 |
| ----------------------------- | ------------------------------------------------------------- | ---------------------------------------------------- |
| channel                       | канал                                                         |                                                      |
| sub-channel                   | потканал                                                      |                                                      |
| server                        | сервер                                                        | never послужитељ                                     |
| server browser                | прегледач сервера                                             |                                                      |
| screen share                  | дељење екрана                                                 | екран, never заслон                                  |
| share your screen             | Подели екран                                                  |                                                      |
| camera                        | камера                                                        |                                                      |
| watch party                   | заједничко гледање                                            |                                                      |
| player                        | плејер                                                        |                                                      |
| playlist                      | листа за репродукцију                                         |                                                      |
| plugin                        | додатак                                                       |                                                      |
| media area (stage)            | медијска област                                               |                                                      |
| whisper                       | шапат (noun), шаптање (permission), Шапни (button)            | shout: викање, Викни                                 |
| Push-to-talk                  | Push-to-talk                                                  | stays English; тастер за Пусх-то-талк                |
| voice activity                | гласовна активност                                            |                                                      |
| mute                          | Искључи микрофон (self) / Утишај (others)                     | state микрофон искључен / утишан/а                   |
| deafen                        | Искључи звук                                                  | state звук искључен; server: Искључи звук на серверу |
| friend                        | пријатељ                                                      |                                                      |
| friend request / chat request | захтев за ћаскање                                             |                                                      |
| direct / private message      | приватна порука                                               |                                                      |
| message                       | порука                                                        |                                                      |
| edited                        | измењено                                                      | the marker on an edited message, in brackets         |
| notification                  | обавештење                                                    | not обавијест                                        |
| settings                      | подешавања                                                    | not поставке                                         |
| profile                       | профил                                                        |                                                      |
| avatar                        | аватар                                                        |                                                      |
| badge                         | значка                                                        |                                                      |
| overlay                       | оверлеј                                                       | оверлеј у игри                                       |
| join                          | Придружи се                                                   | entering a channel: уђи у канал; permission Улазак   |
| leave                         | Напусти                                                       | Изађи из for views (full screen) and voice           |
| connect                       | Повежи се                                                     | state повезан/а                                      |
| disconnect                    | Прекини везу                                                  | state веза прекинута                                 |
| certificate                   | сертификат                                                    | not цертификат                                       |
| fingerprint                   | отисак                                                        |                                                      |
| ban                           | Забрани (verb), забрана (noun)                                |                                                      |
| kick                          | Избаци                                                        |                                                      |
| move                          | Премести                                                      |                                                      |
| nickname / username           | надимак / корисничко име                                      |                                                      |
| register                      | Региструј се                                                  | state регистрован/а                                  |
| admin                         | администратор / Администрација (menu)                         |                                                      |
| permission                    | дозвола                                                       |                                                      |
| invite                        | позивница (noun), Позови (verb)                               |                                                      |
| tray                          | системска трака                                               |                                                      |
| pin                           | Закачи / Откачи                                               |                                                      |
| emoji                         | емоџи                                                         |                                                      |
| file / folder                 | датотека / фасцикла                                           |                                                      |
| upload / download             | отпремање / преузимање                                        |                                                      |
| stream                        | пренос                                                        |                                                      |
| viewer                        | гледалац                                                      | image viewer: прегледач слика                        |
| live                          | уживо                                                         |                                                      |
| chat                          | ћаскање                                                       | verb ћаскати                                         |
| mention                       | помињање                                                      |                                                      |
| follow                        | Прати                                                         | state Пратиш                                         |
| repository                    | репозиторијум                                                 |                                                      |
| install / update              | Инсталирај / Ажурирај                                         | nouns инсталација, ажурирање                         |
| volume                        | јачина звука                                                  |                                                      |
| noise suppression             | потискивање шума                                              |                                                      |
| echo cancellation             | поништавање еха                                               |                                                      |
| hotkey / shortcut             | пречица                                                       | not пречац                                           |
| key (keyboard)                | тастер                                                        | not типка                                            |
| options                       | опције                                                        |                                                      |
| reset                         | Врати на подразумевано (settings) / Поништи (avatar, comment) |                                                      |
| default                       | подразумевано                                                 |                                                      |
| full screen                   | цео екран                                                     |                                                      |
| online / offline              | на мрежи / ван мреже                                          |                                                      |
| relay                         | релеј                                                         | бот релеја                                           |
| peer-to-peer                  | равноправна веза                                              | the short form P2P stays                             |
| end-to-end encrypted          | шифровано с краја на крај                                     |                                                      |
| account                       | налог                                                         | not рачун                                            |
| history                       | историја                                                      | not повијест                                         |
| save / cancel / delete        | Сачувај / Откажи / Избриши                                    | clear history or cache: Обриши                       |
| Do Not Disturb                | Не узнемиравај                                                |                                                      |
| read aloud                    | читање наглас                                                 |                                                      |
| identity                      | идентитет                                                     |                                                      |
| anti-cheat                    | заштита од варања                                             |                                                      |

### Svenska (sv)

Register: informal "du/dig/din" everywhere (no "ni"), gender-neutral "personen"/"hen" instead of "han". Buttons: imperative verb ("Gå med", "Spara", "Bannlys"), never infinitive ("Bannlysa") or present tense ("Bannlyser").

| English                    | Swedish                                                  | Note                                                                          |
| -------------------------- | -------------------------------------------------------- | ----------------------------------------------------------------------------- |
| channel                    | kanal                                                    |                                                                               |
| sub-channel                | underkanal                                               |                                                                               |
| server                     | server (pl. servrar)                                     |                                                                               |
| server browser             | serverlista                                              | (unsure)                                                                      |
| screen share               | skärmdelning                                             |                                                                               |
| share your screen          | dela din skärm                                           |                                                                               |
| camera                     | kamera                                                   |                                                                               |
| watch party                | watch party (ett watch party, partyt)                    | loanword is normal; drop "tittarkväll" (unsure)                               |
| player                     | spelare                                                  | fix "Playerkontroller" → "Spelarkontroller"                                   |
| playlist                   | spellista                                                |                                                                               |
| plugin                     | tillägg                                                  | not leftover "plugin/pluginet/plugins"                                        |
| stage                      | scen                                                     |                                                                               |
| whisper                    | viska                                                    |                                                                               |
| Push-to-talk               | Push-to-talk                                             | stays English, always capitalised (also mid-sentence); "Push-to-talk-tangent" |
| voice activity             | röstaktivitet                                            |                                                                               |
| mute                       | stäng av mikrofonen (self); tysta (others/server)        | state: "mikrofon av"; drop "ljudlös", "Ljud av"                               |
| deafen                     | stäng av ljudet (self); döva / dövad (others/server)     | state: "ljud av"; avoid noun "dövning" (unsure)                               |
| friend                     | vän (pl. vänner)                                         |                                                                               |
| friend request             | vänförfrågan                                             |                                                                               |
| direct message             | direktmeddelande                                         |                                                                               |
| private message            | privat meddelande                                        |                                                                               |
| message                    | meddelande                                               |                                                                               |
| edited                     | redigerat                                                | the marker on an edited chat message, in brackets                             |
| Message deleted            | Meddelandet borttaget                                    | placeholder left by a deleted chat message; never "unsent"                    |
| notification               | avisering                                                | as Android/Windows sv                                                         |
| settings                   | inställningar                                            |                                                                               |
| profile                    | profil                                                   |                                                                               |
| avatar                     | avatar                                                   |                                                                               |
| badge                      | märke                                                    | drop "bricka"                                                                 |
| overlay                    | överlägg                                                 | as Discord sv; not "overlay" (unsure)                                         |
| join                       | gå med                                                   | permission "Enter": "gå in" ok                                                |
| leave                      | lämna                                                    |                                                                               |
| connect                    | anslut / ansluten                                        |                                                                               |
| disconnect                 | koppla från / frånkopplad                                |                                                                               |
| certificate                | certifikat                                               |                                                                               |
| ban                        | bannlys / bannlysning                                    | "Blys/blyst/blysa" is not Swedish; "banna" means scold                        |
| kick                       | sparka ut                                                | drop "Kicka"                                                                  |
| move                       | flytta                                                   |                                                                               |
| comment                    | kommentar                                                |                                                                               |
| nickname                   | smeknamn                                                 |                                                                               |
| username                   | användarnamn                                             |                                                                               |
| register                   | registrera                                               |                                                                               |
| admin                      | admin / administratör                                    | "admin" in short labels                                                       |
| permission                 | behörighet                                               | drop "rättighet", "Ban-rätten"                                                |
| invite                     | inbjudan (pl. inbjudningar)                              |                                                                               |
| tray                       | systemfältet                                             |                                                                               |
| pin                        | fäst                                                     | pin a message/camera                                                          |
| pin version                | lås version / låst tillägg                               | plugin updates; not "fäst" (unsure)                                           |
| reaction                   | reaktion                                                 |                                                                               |
| emoji                      | emoji                                                    |                                                                               |
| file                       | fil                                                      |                                                                               |
| upload                     | uppladdning / ladda upp                                  |                                                                               |
| stream                     | sändning                                                 | Twitch string still English                                                   |
| viewer                     | tittare                                                  | image viewer: "bildvisare"                                                    |
| live                       | Live                                                     | Live rule: sv keeps "Live"                                                    |
| chat                       | chatt                                                    |                                                                               |
| mention                    | omnämnande / nämna                                       |                                                                               |
| activity                   | aktivitet                                                |                                                                               |
| follow                     | följ                                                     |                                                                               |
| repository                 | förråd                                                   |                                                                               |
| install                    | installera                                               |                                                                               |
| update                     | uppdatera / uppdatering                                  |                                                                               |
| volume                     | volym                                                    |                                                                               |
| microphone                 | mikrofon                                                 |                                                                               |
| speaker                    | högtalare (device); talare (person)                      |                                                                               |
| headphones                 | hörlurar                                                 |                                                                               |
| noise suppression          | brusreducering                                           |                                                                               |
| echo cancellation          | ekoreducering                                            |                                                                               |
| push to mute               | Push-to-mute                                             | like Push-to-talk (unsure)                                                    |
| hotkey                     | kortkommando                                             |                                                                               |
| shortcut                   | kortkommando                                             | drop "genväg"                                                                 |
| list (in compounds)        | lista / listan                                           | fix Norwegian "plugin-listen"                                                 |
| send                       | skicka                                                   |                                                                               |
| relay                      | relä (ett relä, reläet, pl. reläer)                      | "Mumpeer-relä"                                                                |
| setup (first-start wizard) | konfiguration / konfigurationsguiden                     | not "installation" (that is installing software) (unsure)                     |
| Auto (option)              | Automatisk; in hints "Automatiskt läge"                  | never bare "Auto"                                                             |
| permission names (lists)   | infinitive ("Bannlysa", "Återställa profiler", "Visa …") | not imperative                                                                |
| quotes                     | ”…”                                                      | never straight "…"                                                            |

### tlhIngan Hol (tlh)

Klingon is a constructed language; `tlh` is its ISO 639-2/639-3 code (there is no ISO 639-1 code). It is offered as a fun extra and is never picked from the system language.

- Script: the standard Latin transcription only (no pIqaD). Letter case is part of the spelling and is never changed, not even at the start of a sentence or a title: `q` and `Q`, `H` and `h`, `D`, `I`, `S` are different letters (`qon` record, `Qon` is no word). The glottal stop is the plain apostrophe `'` (U+0027), never a typographic ’.
- Register: Klingon has no formal or informal "you"; write direct, terse and blunt, as a warrior would. Word order is object–verb–subject.
- Buttons and menu actions: imperative with `yI-` (no object or a singular object: `yImuv` Join, `yIpol` Save, `jIHlIj yI'ang` Share your screen); `HI-` when the object is "me". States and labels use the bare verb or a noun.
- `{{placeholders}}` and `<0>…</0>` tags are copied exactly; only their position may move. Brand and service names stay unchanged (Mumcord, Mumble, mumpeer, mumbot, YouTube …), as do Push-to-talk, the technical names and abbreviations listed above (except "OK" → "lu'").
- Numbers: write `{{count}}` before the noun (`{{count}} QIn`) and leave the noun without the plural suffix, as Klingon does after a number.
- Plurals: Klingon uses **only the `_other` form**. Add `key_other` for every English plural set and no `_one`, `_two`, `_few`, `_many` or `_zero` keys. The app resolves Klingon plurals like Chinese (`other` only), because Intl.PluralRules has no Klingon data.
- Where canon Klingon has no word, use a short descriptive paraphrase (`chelwI'` "adder" for plugin, `jabwI'` "server (of food)" for server) or a loan word spelled the Klingon way (`'eQo'`), as Klingon software localisations do. Do not invent new roots.

| English                    | Klingon                                                      | Note                                                       |
| -------------------------- | ------------------------------------------------------------ | ---------------------------------------------------------- |
| channel                    | Qum He (pl. Qum Hemey)                                       | "communication route"                                      |
| sub-channel                | Qum He mach                                                  | "small channel"                                            |
| server                     | jabwI' (pl. jabwI'mey)                                       | canon "one who serves"; the usual Klingon tech word        |
| server browser             | jabwI' tetlh                                                 | tetlh = list                                               |
| screen share               | jIH 'angghach                                                | jIH = screen, 'ang = show                                  |
| share your screen          | jIHlIj yI'ang                                                | "show your screen!"                                        |
| camera                     | mIllogh qonwI'                                               | canon: picture recorder                                    |
| watch party                | bej ghom                                                     | "watching gathering"                                       |
| player                     | chu'wI'                                                      | "one that plays"                                           |
| playlist                   | chu' tetlh                                                   |                                                            |
| plugin                     | chelwI' (pl. chelwI'mey)                                     | chel = add                                                 |
| stage                      | QIch Daq                                                     | "speech place"                                             |
| whisper                    | ghoghHom                                                     | "little voice"; verb: ghoghHom yIlo'                       |
| Push-to-talk               | Push-to-talk                                                 | stays English                                              |
| voice activity             | ghogh vang                                                   |                                                            |
| mute                       | yItam (self); yItammoH (others/server)                       | state: tam; canon tam = be quiet                           |
| deafen                     | wab yImev (self); QoyQo'moH (others/server)                  | state: wab Hutlh                                           |
| friend                     | jup (pl. juppu')                                             | canon                                                      |
| friend request             | jup tlhobghach                                               | tlhob = ask, request                                       |
| direct message             | QIn nIteb                                                    | nIteb = alone, one to one                                  |
| private message            | QIn pegh                                                     | "secret message"                                           |
| message                    | QIn (pl. QInmey)                                             | canon                                                      |
| edited                     | choHlu'pu'                                                   | the marker on an edited chat message, in brackets          |
| Message deleted            | QIn teqlu'pu'                                                | placeholder left by a deleted chat message; never "unsent" |
| notification               | ghuHmoHghach (pl. ghuHmoHghachmey)                           | ghuHmoH = alert, warn                                      |
| settings                   | SeHlaw                                                       | canon: control panel                                       |
| profile                    | ghot De'                                                     | "person's data"                                            |
| avatar                     | mIllogh                                                      | canon: picture                                             |
| badge                      | Degh                                                         | canon: badge, emblem                                       |
| overlay                    | Dung jIH                                                     | "screen above"                                             |
| join                       | yImuv                                                        | canon muv = join                                           |
| leave                      | yImej                                                        | canon mej = leave, depart                                  |
| connect                    | yIrar / rarlu'pu'                                            | canon rar = connect                                        |
| disconnect                 | yIrarHa' / rarHa'lu'pu'                                      |                                                            |
| certificate                | ngu'meH chaw'                                                | "permit for identifying"                                   |
| ban                        | yIghIm / ghImghach                                           | canon ghIm = exile, banish                                 |
| kick                       | yIpup                                                        | canon pup = kick                                           |
| move                       | yIvIHmoH                                                     | vIHmoH = cause to move                                     |
| comment                    | QInHom                                                       | "little message"                                           |
| nickname                   | pongHom                                                      | "little name"                                              |
| username                   | lo'wI' pong                                                  |                                                            |
| register                   | yIqon / qonlu'pu'                                            | canon qon = record                                         |
| admin                      | loHwI'                                                       | canon loH = administer                                     |
| permission                 | chaw'                                                        | canon: permit, allow                                       |
| invite                     | yIrI' / rI'ghach                                             | canon rI' = hail, summon                                   |
| tray                       | pat 'aplo'                                                   | "system container"                                         |
| pin                        | yIHuS                                                        | canon HuS = hang, suspend                                  |
| pin version                | ghunmeH De' yIngaQmoH                                        | "lock the version"; not HuS                                |
| reaction                   | jang                                                         | canon jang = respond                                       |
| emoji                      | emoji                                                        | loan word                                                  |
| file                       | ta (pl. tamey)                                               | canon ta = record, log                                     |
| upload                     | yIlI' / lI'ghach                                             | canon lI' = transmit data                                  |
| stream                     | lI'ghach                                                     |                                                            |
| viewer                     | bejwI' (pl. bejwI'pu')                                       | image viewer: mIllogh 'aghwI'                              |
| live                       | DaH                                                          | "now"                                                      |
| chat                       | ja'chuq                                                      | canon ja'chuq = confer                                     |
| mention                    | pong                                                         | "name (someone)"                                           |
| activity                   | vang                                                         |                                                            |
| follow                     | yItlha'                                                      | canon tlha' = follow                                       |
| repository                 | polmeH Daq                                                   | "place for keeping"                                        |
| install                    | yIjom                                                        | canon jom = install                                        |
| update                     | yIchu'moH / chu'moHghach                                     | "make new"                                                 |
| volume                     | wab HoS                                                      | "sound strength"                                           |
| microphone                 | ghogh qonwI'                                                 | "voice recorder"                                           |
| speaker                    | jachwI' (device); jatlhwI' (person)                          |                                                            |
| headphones                 | teS jachwI'                                                  | "ear speaker"                                              |
| noise suppression          | chuS jey                                                     | "defeat noise"; canon chuS = be noisy                      |
| echo cancellation          | 'eQo' Qaw'                                                   | loan word 'eQo' + Qaw' = destroy                           |
| push to mute               | Push-to-mute                                                 | like Push-to-talk                                          |
| hotkey                     | leQ                                                          | canon: switch, button                                      |
| shortcut                   | leQ                                                          |                                                            |
| list (in compounds)        | tetlh                                                        | canon                                                      |
| send                       | yIngeH                                                       | canon ngeH = send                                          |
| relay                      | lI'wI'                                                       | "transmitter"                                              |
| setup (first-start wizard) | taghghach / tagh SeHlaw                                      | tagh = begin                                               |
| Auto (option)              | SeH'egh                                                      | "controls itself"                                          |
| communicate                | Qum                                                          | canon                                                      |
| shout, call out            | jach                                                         | canon                                                      |
| speech                     | QIch                                                         | canon                                                      |
| tell, report               | ja'                                                          | canon                                                      |
| sentence, text line        | mu'tlhegh                                                    | canon                                                      |
| data, information          | De'                                                          | canon                                                      |
| code                       | ngoq                                                         | canon                                                      |
| language                   | Hol                                                          | canon                                                      |
| voice                      | ghogh                                                        | canon                                                      |
| screen, monitor            | jIH                                                          | canon                                                      |
| immediately                | SIbI'                                                        | canon                                                      |
| computer                   | De'wI'                                                       | canon                                                      |
| user                       | lo'wI' (pl. lo'wI'pu')                                       |                                                            |
| password                   | ngoq pegh                                                    | "secret code"                                              |
| error                      | Qagh                                                         | canon                                                      |
| search                     | yInej                                                        | canon nej = look for                                       |
| cancel                     | yIqIl                                                        | canon qIl = cancel                                         |
| close                      | yISoQmoH                                                     | canon                                                      |
| open                       | yIpoSmoH                                                     | canon                                                      |
| delete, remove             | yIteq                                                        | canon teq = remove                                         |
| save                       | yIpol                                                        | canon pol = keep                                           |
| edit                       | yIchoH                                                       | canon choH = change                                        |
| help                       | QaH                                                          | canon                                                      |
| back                       | yIchegh                                                      | chegh = return                                             |
| yes / no                   | HIja' / ghobe'                                               | canon                                                      |
| OK                         | lu'                                                          | canon acknowledgement; replaces "OK"                       |
| permission names (lists)   | bare verb stem ("ghIm", "vIHmoH", "jIH yI'ang" → "jIH 'ang") | no yI- prefix                                              |
| quotes                     | “…”                                                          | never straight "…"                                         |
| website                    | De' Daq                                                      |                                                            |
| internet                   | Hoch De' Daqmey                                              |                                                            |
| security score             | Hung mI'                                                     |                                                            |
| risk (low/medium/high)     | Qob mach / motlh / tIn                                       |                                                            |
| version                    | ghunmeH De'                                                  |                                                            |
| official                   | Mumcord vo'                                                  | "from Mumcord"                                             |
| clipboard                  | lIngmeH Daq                                                  |                                                            |
| Do Not Disturb             | HInuQQo'                                                     | "don't annoy me!"                                          |
| theme                      | rItlh                                                        | canon rItlh = paint                                        |
| arrow keys                 | naQjejHom leQmey                                             |                                                            |
| mouse                      | vIHwI'                                                       | "mover"                                                    |
| apps                       | ghunmey                                                      |                                                            |
| tab                        | 'ay'                                                         | canon 'ay' = section                                       |
| online                     | naDev                                                        | "here"                                                     |
| web page                   | De' Daq nav                                                  |                                                            |
| unofficial                 | nov                                                          | canon nov = alien                                          |
| media area                 | HaSta Daq                                                    | "display place"                                            |
| key (signing key)          | ngaQHa'moHwI'                                                | "unlocker"                                                 |
| mirror (repository)        | cha'DIch Daq                                                 | "second place"                                             |

### Türkçe (tr)

Turkish follows the everyday wording of the large Turkish apps (Windows, Android, Discord): Turkish words where they are in normal use ("sunucu", "ayarlar", "eklenti"), loanwords only where Turkish users really say them ("kamera", "profil", "avatar").

- Register: informal **sen** everywhere, never "siz" or "-iniz" endings. Buttons and menu actions are the bare imperative ("Katıl", "Kaydet", "Yükle", "Ekranını paylaş"); tabs and labels are nouns ("Ayarlar", "Arkadaşlar"); states use the past participle ("Susturuldu", "Bağlı").
- Questions before an action use the passive "-sın mı?" form, which needs no person ending ("Bu sunucu silinsin mi?").
- Placeholders: Turkish attaches case endings to nouns, and an ending after `{{placeholder}}` depends on the vowels of the value. Build the sentence so that no ending follows a placeholder: put the placeholder after a label ("Kanal: {{channel}}"), in front of a Turkish noun that takes the ending ("{{name}} adlı kullanıcı", "{{channel}} kanalına"), or at the end. `{{count}}` before a noun is fine, because the noun stays singular after a number ("{{count}} kişi", never "kişiler").
- Product and service names take endings with an apostrophe, as Turkish does for proper names: "Mumcord'u", "Mumble'a", "Mumcord'da", "YouTube'dan".
- Letters: the dotted İ/i and dotless I/ı are different letters. `<html lang="tr">` is set while Turkish is active, so CSS `text-transform: uppercase` writes "i" as "İ" correctly; text written in capitals in the files uses İ and I by Turkish rules ("CANLI").
- Typography: quotes “…”, ellipsis "…", spaced en dash " – ". Sentence case in titles and buttons ("Sunucu ekle", not "Sunucu Ekle").
- Plurals: `_one` and `_other`. Both forms have the same noun ("{{count}} mesaj"), because Turkish does not pluralise after a number; write `{{count}}` in both.

| English                 | Turkish           | Note                                              |
| ----------------------- | ----------------- | ------------------------------------------------- |
| channel                 | kanal             |                                                   |
| sub-channel             | alt kanal         |                                                   |
| server                  | sunucu            |                                                   |
| server browser          | sunucu tarayıcısı |                                                   |
| screen share            | ekran paylaşımı   |                                                   |
| share your screen       | Ekranını paylaş   | button/title                                      |
| camera                  | kamera            |                                                   |
| watch party             | birlikte izleme   |                                                   |
| player                  | oynatıcı          |                                                   |
| playlist                | çalma listesi     |                                                   |
| plugin                  | eklenti           |                                                   |
| stage                   | sahne             | (unsure)                                          |
| whisper                 | fısıltı           | verb "fısılda"                                    |
| Push-to-talk            | Push-to-talk      | stays English; "bas-konuş" is not used            |
| voice activity          | ses etkinliği     | VAD mode                                          |
| mute                    | sustur            | state "susturuldu"; unmute "sesini aç"            |
| deafen                  | sağırlaştır       | state "sağırlaştırıldı", as Discord TR            |
| friend                  | arkadaş           |                                                   |
| friend request          | arkadaşlık isteği |                                                   |
| direct message          | doğrudan mesaj    |                                                   |
| private message         | özel mesaj        |                                                   |
| message                 | mesaj             |                                                   |
| edited                  | düzenlendi        | the marker on an edited chat message, in brackets |
| Message deleted         | Mesaj silindi     | placeholder left by a deleted chat message        |
| notification            | bildirim          |                                                   |
| settings                | ayarlar           |                                                   |
| profile                 | profil            |                                                   |
| avatar                  | avatar            | not "profil resmi"                                |
| badge                   | rozet             |                                                   |
| overlay                 | oyun içi katman   | short form "katman" (unsure)                      |
| join                    | katıl             |                                                   |
| leave                   | ayrıl             |                                                   |
| connect                 | bağlan            | state "bağlı"                                     |
| disconnect              | bağlantıyı kes    | state "bağlantı kesildi"                          |
| certificate             | sertifika         |                                                   |
| ban                     | yasakla           | noun "yasak"                                      |
| kick                    | at                | "sunucudan at"; noun "atma"                       |
| move                    | taşı              |                                                   |
| comment                 | yorum             | the Mumble profile comment                        |
| nickname                | takma ad          |                                                   |
| username                | kullanıcı adı     |                                                   |
| register                | kaydol            | register someone: "kaydet"; state "kayıtlı"       |
| admin                   | yönetici          | the section: "yönetim"                            |
| permission (plugin)     | izin              | as Android app permissions                        |
| permission (server ACL) | yetki             | Mumble channel rights                             |
| invite                  | davet et          | the thing sent: "davet"                           |
| tray                    | sistem tepsisi    |                                                   |
| pin                     | sabitle           | state "sabitlendi"                                |
| reaction                | tepki             |                                                   |
| emoji                   | emoji             |                                                   |
| file                    | dosya             |                                                   |
| upload                  | karşıya yükle     | noun "yükleme"; keeps it apart from install       |
| stream                  | yayın             |                                                   |
| viewer                  | izleyici          | image viewer: "görüntüleyici"                     |
| live                    | canlı             | badge "CANLI"                                     |
| chat                    | sohbet            | not "chat"                                        |
| mention                 | bahsetme          | verb "bahset"                                     |
| activity                | etkinlik          | not "aktivite"                                    |
| follow                  | takip et          | noun "takip"                                      |
| repository              | depo              |                                                   |
| install                 | yükle             | noun "yükleme"; uninstall "kaldır"                |
| update                  | güncelle          | noun "güncelleme"                                 |
| volume                  | ses düzeyi        |                                                   |
| microphone              | mikrofon          |                                                   |
| speaker                 | hoparlör          | person talking: "konuşan"                         |
| headphones              | kulaklık          |                                                   |
| noise suppression       | gürültü bastırma  |                                                   |
| echo cancellation       | yankı giderme     |                                                   |
| push to mute            | Push-to-mute      | kept like Push-to-talk (unsure)                   |
| hotkey                  | kısayol tuşu      |                                                   |
| shortcut                | kısayol           |                                                   |
| theme                   | tema              |                                                   |
| dark                    | koyu              |                                                   |
| light                   | açık              | theme                                             |
| tip                     | ipucu             |                                                   |
| wizard                  | sihirbaz          |                                                   |
| import                  | içe aktar         | noun "içe aktarma"                                |
| audio                   | ses               |                                                   |
| relay                   | aktarıcı          | mumpeer relay; path label "Aktarıcı" (unsure)     |
| direct (path)           | doğrudan          |                                                   |
| identity                | kimlik            | client certificate identity                       |
| link                    | bağlantı          | link preview: "bağlantı önizlemesi"               |
| Beta                    | Beta              |                                                   |
| data saver              | Veri tasarrufu    | camera quality option                             |
| fps                     | fps               |                                                   |
| positional audio        | konumsal ses      |                                                   |
### Українська (uk)

Ukrainian is written in Ukrainian Cyrillic with its own letters і, ї, є, ґ and the apostrophe ʼ written as the typographic apostrophe ’ ("об’єкт", "пам’ять"). It is never Russian: no ы, э, ё, ъ, and no Russian words or forms ("настройки", "пользователь", "сервер подключён" are wrong; "налаштування", "користувач", "підключено" are right). Follow the wording of Windows, Android, Firefox and Discord in Ukrainian.

- Register: informal **ти** everywhere ("твій", "можеш", "обери"), as Discord in Ukrainian does; never formal "Ви/ваш" or "-іть" imperatives ("Оберіть", "Натисніть"). Pronouns lower case mid-sentence.
- Buttons and menu actions: 2nd person singular imperative, shortest form ("Збережи", "Приєднайся", "Встанови", "Перемісти"); tabs, headings, permission names and status labels use nouns or verbal nouns ("Налаштування", "Встановлення", "Шепіт").
- Gender: past-tense verbs about people use the masculine form with "(-ла)" only where a person is the subject and it reads naturally; prefer neutral wording ("{{name}} приєднується", "{{name}}: запрошення надіслано").
- Typography: quotes «…», dash "—" with spaces, ellipsis "…", menu paths with "→".
- Plurals: `_one` (1, 21, 31 …), `_few` (2–4, 22–24 …), `_many` (0, 5–20, 25–30 …) and `_other` (fractions); every pluralised key has all four forms, each with `{{count}}`.
- System language: only `uk` picks Ukrainian; `ru` never does.

| English              | Ukrainian                                     | Note                                                         |
| -------------------- | --------------------------------------------- | ------------------------------------------------------------ |
| channel              | канал                                         |                                                              |
| sub-channel          | підканал                                      |                                                              |
| server               | сервер                                        |                                                              |
| server browser       | каталог серверів                              |                                                              |
| screen share         | демонстрація екрана                           | button "Показати екран"                                      |
| camera               | камера                                        |                                                              |
| watch party          | спільний перегляд                             |                                                              |
| player               | програвач                                     |                                                              |
| playlist             | список відтворення                            |                                                              |
| plugin               | плагін                                        |                                                              |
| stage                | сцена                                         |                                                              |
| whisper              | шепіт (noun), шепотіти (verb), Шепни (button) |                                                              |
| Push-to-talk         | Push-to-talk                                  | stays English; "клавіша Push-to-talk"                        |
| voice activity       | голосова активація                            | talk mode; "голосова активність" only for the event          |
| mute                 | вимкни мікрофон / мікрофон вимкнено           | "Заглуш" when muting another person                          |
| deafen               | вимкни звук / звук вимкнено                   |                                                              |
| friend               | друг / друзі                                  |                                                              |
| friend request       | запит у друзі                                 |                                                              |
| direct message       | особисте повідомлення                         | same as private message                                      |
| private message      | особисте повідомлення                         |                                                              |
| message              | повідомлення                                  |                                                              |
| edited               | змінено                                       | the marker on an edited chat message                         |
| Message deleted      | Повідомлення видалено                         |                                                              |
| notification         | сповіщення                                    | never "повідомлення" for notifications                       |
| settings             | налаштування                                  | never "настройки"                                            |
| profile              | профіль                                       |                                                              |
| avatar               | аватар                                        |                                                              |
| badge                | значок                                        |                                                              |
| overlay              | оверлей                                       | as in Ukrainian gaming apps                                  |
| join                 | приєднайся / приєднатися                      |                                                              |
| leave                | вийди / залишити                              | "Leave voice" → "Вийти з голосового каналу"                  |
| connect              | підключися / підключено                       |                                                              |
| disconnect           | відключися / відключено                       |                                                              |
| certificate          | сертифікат                                    |                                                              |
| ban                  | заблокуй / бан / блокування                   |                                                              |
| kick                 | вижени / вигнання                             |                                                              |
| move                 | перемісти                                     |                                                              |
| comment              | коментар                                      |                                                              |
| nickname             | псевдонім                                     |                                                              |
| username             | ім’я користувача                              |                                                              |
| register             | зареєструй / зареєстровано                    |                                                              |
| admin                | адміністратор                                 | "Адмін" only as short menu label                             |
| permission           | дозвіл                                        |                                                              |
| invite               | запрошення / запроси                          |                                                              |
| tray                 | системний трей                                |                                                              |
| pin                  | закріпи / закріплено                          |                                                              |
| ping                 | пінг                                          |                                                              |
| reaction             | реакція                                       |                                                              |
| emoji                | емодзі                                        |                                                              |
| file                 | файл                                          |                                                              |
| upload               | завантаження / вивантаж                       | upload = "надіслати" in chat context                         |
| download             | завантаж / завантаження                       |                                                              |
| stream               | трансляція                                    |                                                              |
| viewer               | глядач / глядачі                              |                                                              |
| live                 | наживо                                        | the badge on a share or camera                               |
| chat                 | чат                                           |                                                              |
| mention              | згадка                                        |                                                              |
| activity             | активність                                    |                                                              |
| follow               | стеж / стеження                               | following another user between channels                      |
| repository           | репозиторій                                   |                                                              |
| install              | встанови / встановлення                       |                                                              |
| update               | оновлення / онови                             |                                                              |
| volume               | гучність                                      |                                                              |
| microphone           | мікрофон                                      |                                                              |
| speaker (device)     | динаміки                                      |                                                              |
| speaker (person)     | доповідач                                     |                                                              |
| headphones           | навушники                                     |                                                              |
| noise suppression    | шумозаглушення                                |                                                              |
| echo cancellation    | придушення луни                               |                                                              |
| push to mute         | Push-to-mute                                  | stays English like Push-to-talk                              |
| hotkey / shortcut    | гаряча клавіша / сполучення клавіш            | short form "клавіша"                                         |
| theme                | тема                                          |                                                              |
| dark / light (theme) | темна / світла                                |                                                              |
| tip                  | порада                                        |                                                              |
| wizard               | майстер                                       |                                                              |
| import               | імпорт / імпортуй                             |                                                              |
| link                 | посилання                                     | "links" between channels = "зв’язки"                         |
| favourite / favorite | вибране                                       | "Додати до вибраного"                                        |
| Mumcord              | Mumcord                                       | not declined; "у Mumcord", "застосунок Mumcord" where needed |
| app                  | застосунок                                    | never "приложение"/"додаток"                                 |
| preset               | пресет                                        |                                                              |
| system keychain      | системне сховище ключів                       | chip "Сховище ключів"                                        |
| secure storage       | захищене сховище системи                      |                                                              |
| online / offline     | у мережі / не в мережі                        |                                                              |
| relay                | ретранслятор                                  |                                                              |
### 繁體中文（台灣）(zh-TW)

Traditional Chinese as written in Taiwan, following the Taiwanese localisations of Windows, macOS, Android, Firefox and Discord. It is translated from English, not converted from the Simplified Chinese (zh) files: many software words differ between Taiwan and mainland China, and the Taiwanese word is always the one to use (檔案 not 文件, 伺服器 not 服务器, 設定 not 设置, 影片 not 视频, 軟體 not 软件, 網路 not 网络, 程式 not 程序, 資訊 not 信息, 預設 not 默认, 連線 not 连接).

- Register: address the user as **你**, never 您, as Taiwanese chat and gaming apps (Discord, LINE) do. Buttons and menu entries are short verbs or verb phrases ("加入", "儲存", "移除", "重新命名"); tabs and titles are bare nouns ("設定", "好友"). No "請" on buttons; use it sparingly in instructions ("請選擇一個檔案").
- Characters: Traditional characters with the Taiwanese standard forms (台 is fine in 台灣; use 裡 not 裏, 為 not 爲, 線 not 綫, 啟 not 啓, 群組, 麥克風). Never mix in Simplified characters.
- Punctuation: full-width ，。：；！？（）、「」『』 in Chinese text; quotes are 「」, nested 『』. Ellipsis is "…" (or "……" in running sentences). No end mark on buttons, labels and titles. Brackets around Latin-only content may stay half-width when the whole content is Latin (e.g. "(Opus)").
- Spacing: one half-width space between Chinese text and a Latin word, a number or a `{{placeholder}}` ("連線到 {{server}}", "{{count}} 個頻道", "Mumcord 無法…"), as the Simplified files do; no space next to full-width punctuation ("{{name}}：").
- Latin script stays for: product and service names (Mumcord, Mumble, mumpeer, mumbot, YouTube, Spotify, Twitch, GitHub, Discord, TeamSpeak), Push-to-talk and PTT, the technical names and abbreviations in "Words that stay in English" (Opus, TLS, QUIC, P2P, SHA-256, RNNoise, VAD, Mumble Link, GIF, URL, ID, IP, OK, CPU, GPU), file names, paths, commands, codec names, units (ms, kbit/s, MB, px, Hz, dB, fps), keyboard shortcuts and key names (Ctrl+K, Shift, Enter, Esc). "Beta" is written "Beta".
- Plurals: only the `_other` form. Add `key_other` for every English plural set, no `_one`. Use a measure word where Chinese needs one ("{{count}} 個頻道", "{{count}} 位使用者", "{{count}} 則訊息", "{{count}} 個檔案").
- Names of tabs, buttons and menu entries inside a sentence are written exactly as their own label reads, in 「」 where the sentence would otherwise be unclear ("設定 → 隱私", "按下「儲存」"). Menu paths of the operating system stay in English as the English text has them.

| English               | 繁體中文（台灣） | Note                                      |
| --------------------- | ---------------- | ----------------------------------------- |
| channel               | 頻道             | measure word 個                           |
| sub-channel           | 子頻道           |                                           |
| server                | 伺服器           | never 服務器                              |
| server browser        | 伺服器瀏覽器     |                                           |
| connect / connection  | 連線             | verb and noun                             |
| disconnect            | 中斷連線         |                                           |
| settings              | 設定             | never 設置                                |
| file                  | 檔案             | never 文件                                |
| folder                | 資料夾           |                                           |
| video                 | 影片 / 視訊      | 影片 for a clip or stream; 視訊 for calls |
| software              | 軟體             |                                           |
| network               | 網路             |                                           |
| program / app         | 程式 / 應用程式  |                                           |
| information           | 資訊             |                                           |
| default               | 預設             |                                           |
| user                  | 使用者           | measure word 位                           |
| friend                | 好友             |                                           |
| message               | 訊息             | measure word 則                           |
| chat                  | 聊天             |                                           |
| private message       | 私人訊息         |                                           |
| microphone            | 麥克風           |                                           |
| speaker / output      | 喇叭 / 輸出      |                                           |
| headphones            | 耳機             |                                           |
| audio                 | 音訊             |                                           |
| volume                | 音量             |                                           |
| mute / unmute         | 靜音 / 取消靜音  |                                           |
| deafen / undeafen     | 拒聽 / 取消拒聽  | Mumble's "deaf"; turns off all sound      |
| screen share          | 螢幕分享         |                                           |
| camera                | 攝影機           |                                           |
| watch party           | 一起看           |                                           |
| stage                 | 舞台             |                                           |
| whisper               | 悄悄話           |                                           |
| overlay               | 遊戲內覆蓋層     |                                           |
| plugin                | 外掛程式         | short form 外掛 in tight labels           |
| codec                 | 編解碼器         |                                           |
| ping                  | 延遲 (Ping)      | "Ping" alone in tight labels              |
| live (badge)          | 直播             |                                           |
| avatar                | 頭像             |                                           |
| badge                 | 徽章             |                                           |
| profile               | 個人檔案         |                                           |
| certificate           | 憑證             | never 證書                                |
| identity              | 身分             | Taiwanese spelling 身分, not 身份         |
| password              | 密碼             |                                           |
| account               | 帳號             |                                           |
| notification          | 通知             |                                           |
| Do Not Disturb        | 勿擾             |                                           |
| recording             | 錄製 / 錄音      |                                           |
| upload / download     | 上傳 / 下載      |                                           |
| install / uninstall   | 安裝 / 解除安裝  |                                           |
| update                | 更新             |                                           |
| repository (plugins)  | 套件庫           |                                           |
| signature             | 簽章             |                                           |
| security score        | 安全評分         |                                           |
| permission            | 權限             |                                           |
| clipboard             | 剪貼簿           |                                           |
| theme                 | 主題             |                                           |
| tab                   | 分頁             |                                           |
| online / offline      | 線上 / 離線      |                                           |
| shortcut              | 快速鍵           |                                           |
| search                | 搜尋             |                                           |
| link                  | 連結             |                                           |
| quality               | 畫質 / 音質      | by medium                                 |
| bitrate               | 位元速率         |                                           |
| latency               | 延遲             |                                           |
| apps (menu)           | 應用程式         |                                           |
| official / unofficial | 官方 / 非官方    |                                           |
| version               | 版本             |                                           |
### 繁體中文（香港） (zh-HK)

Traditional Chinese as written in Hong Kong software: written standard Chinese (書面語) in Traditional characters, with the vocabulary of Hong Kong user interfaces where it differs from Taiwan or the mainland. It is not colloquial Cantonese: no 嘅, 咗, 唔, 冇, 喺 in UI text. The folder is `zh-HK`, the stored setting is `zh-HK`, and Mumcord picks it for system languages zh-HK, zh-MO, zh-Hant-HK and zh-Hant-MO. It is translated from English, never converted from the Simplified `zh` files; `zh` may be consulted for the meaning only.

- Register: address the user as 你, never 您, like the informal rule above. Buttons and menu entries are bare verbs or verb–object phrases ("加入", "儲存", "分享螢幕"); states use 已… ("已連接", "已靜音") or 正在…/…中 ("連接中…", "正在說話").
- Hong Kong vocabulary, not Taiwan or mainland terms: 用戶 (not 使用者/用户), 軟件 and 硬件 (not 軟體/硬體), 網絡 (not 網路), 互聯網, 上載 (not 上傳), 數碼 (not 數位), 私隱 (not 隱私), 解像度 (not 解析度), 質素 for quality (畫質 for picture quality), 帳戶 (not 帳號), 身份 (not 身分), 地址 for IP and web addresses (not 位址), 數據 for data, 資料 for information and personal details, 證書 (not 憑證), 在線 (not 線上), 甚麼 (not 什麼), 這裏 (not 這裡).
- Script: Traditional characters with the Hong Kong forms 裏 (not 裡) and 着 (not 著) for the verb particle. Latin script stays for the terms in "Words that stay in English", product and service names, file names, paths, commands, codec names and units (ms, kbit/s, MB, fps, Hz, dB). "Beta" stays "Beta". Push-to-talk stays in English.
- Spacing: one half-width space between Chinese and Latin letters, digits or placeholders ("連接至 {{server}}", "10 ms 封包"), as in the `zh` files; no space next to full-width punctuation.
- Punctuation: full-width ，。：；！？（） in Chinese text; corner brackets 「」 for quotes and for names of buttons, tabs and settings inside a sentence ("在「設定 → 插件」中管理"); 『』 for a quote inside a quote. Ellipsis in a running label ("載入中…") stays a single "…" like English; in a sentence it is "……". Half-width punctuation stays inside Latin text, keys and code (Ctrl+K, https://…). Menu paths of the operating system stay in English as the English text has them (System Settings → Privacy & Security).
- Plurals: Chinese has only the `_other` form, so write `{{count}}` with a measure word that fits every number: 個 (servers, channels, files, plugins), 人 or 名 (people, viewers), 則 (messages, notifications), 項 (settings, permissions), 張 (pictures), 次 (times). Never a fixed "一".
- Placeholders move to where Chinese grammar puts them; a sentence about a person usually starts with the name ("{{name}} 正在說話"). Avoid gendered pronouns (他/她) for a placeholder: use 對方 or repeat the name.

| English                 | 繁體中文（香港）   | Note                                                  |
| ----------------------- | ------------------ | ----------------------------------------------------- |
| settings                | 設定               |                                                       |
| server                  | 伺服器             |                                                       |
| channel / sub-channel   | 頻道 / 子頻道      |                                                       |
| user                    | 用戶               | not 使用者                                            |
| member                  | 成員               |                                                       |
| file / folder           | 檔案 / 資料夾      |                                                       |
| plugin                  | 插件               | the usual Hong Kong word; not 外掛程式                |
| repository              | 存放庫             |                                                       |
| identity / certificate  | 身份 / 證書        |                                                       |
| fingerprint             | 指紋               |                                                       |
| mute / deafen           | 靜音 / 拒聽        | "server mute" 伺服器靜音                              |
| whisper / shout         | 密語 / 呼喊        |                                                       |
| listen (to a channel)   | 收聽               |                                                       |
| follow (a channel)      | 關注               | unfollow 取消關注                                     |
| screen share            | 螢幕分享           | verb 分享螢幕                                         |
| camera                  | 鏡頭               | the webcam; camera room 鏡頭室                        |
| watch party             | 同步觀看           | "watch together" 一齊觀看                             |
| media area              | 媒體區             |                                                       |
| in-game overlay         | 遊戲內覆蓋層       |                                                       |
| relay                   | 中繼站             | relay bot 中繼機械人                                  |
| peer-to-peer / direct   | 點對點 / 直接      |                                                       |
| end-to-end encrypted    | 端對端加密         |                                                       |
| upload / download       | 上載 / 下載        |                                                       |
| resolution / frame rate | 解像度 / 幀率      |                                                       |
| quality                 | 質素 / 畫質        | 畫質 for picture quality                              |
| codec / encoder         | 編解碼器 / 編碼器  |                                                       |
| graphics card           | 顯示卡             | hardware 硬件, software 軟件                          |
| bitrate / bandwidth     | 位元率 / 頻寬      |                                                       |
| noise suppression       | 降噪               | echo cancellation 回音消除                            |
| microphone / speakers   | 麥克風 / 喇叭      |                                                       |
| voice activation        | 聲音啟動           |                                                       |
| hotkey / shortcut       | 快捷鍵             |                                                       |
| Do Not Disturb          | 請勿打擾           | in 「」 inside a sentence; short badge 勿擾           |
| notification            | 通知               |                                                       |
| private message         | 私人訊息           | message request 訊息請求, chat request 聊天請求       |
| friend                  | 好友               |                                                       |
| block / ban / kick      | 封鎖 / 封禁 / 踢出 | block is the user's own; ban is the server's          |
| register                | 註冊               |                                                       |
| profile / avatar        | 個人資料 / 頭像    | comment (Mumble profile text) 簡介                    |
| privacy                 | 私隱               |                                                       |
| activity (feed)         | 動態               | plugin activity 插件活動                              |
| live (badge)            | 直播               |                                                       |
| recording / record      | 錄製               | recording file 錄製檔                                 |
| read aloud              | 朗讀               |                                                       |
| theme / dark / light    | 主題 / 深色 / 淺色 |                                                       |
| system tray             | 系統匣             | minimize to tray 最小化至系統匣                       |
| quit                    | 結束               | "結束 Mumcord"; not 退出 (that is "exit" full screen) |
| try again / retry       | 再試一次 / 重試    |                                                       |
| dismiss                 | 關閉               |                                                       |
| discard                 | 捨棄               |                                                       |
| undo                    | 復原               |                                                       |
| crash                   | 當機               |                                                       |
| security score          | 安全評分           | low / medium / high risk 低 / 中 / 高風險             |
| beta                    | Beta               |                                                       |
