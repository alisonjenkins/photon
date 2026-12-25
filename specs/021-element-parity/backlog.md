# Feature Backlog: Element's requests, Discord, Zoom and Teams (spec 021)

Surveyed 2026-12-22. 2,152 issues were read from their titles and the first part of each body: all
open T-Enhancement issues of element-web, element-call, element-meta, element-x-android and
element-x-ios, plus up to 100 of the most-voted unlabelled ones per repo. Discord, Zoom and Teams
were surveyed from public pages, mostly through search summaries, since their help sites refuse
direct reads.

These are candidates, not commitments. FR-001 covers [parity.md](parity.md) only. A row moves into
parity.md or a spec when it is picked.

- **Photon today**: what exists now. It was checked in the code for every Priority 1 row. For other
  rows it is a short note that may not have been checked.
- **Wanted by**: "Element +N" is the sum of thumbs up over the matching issues, with links to the
  top three. Discord, Zoom and Teams link to one source page each, if the app offers it.
- **Size**: an estimate in PRs. S is one, M two or three, L four or more.
- **Priority**: 1, a small group that chats, games and holds calls would miss it soon, and it is
  feasible. 2, useful. 3, niche, or large with little demand.
- **Notes**: what it depends on. MSC numbers are Matrix spec proposals. "Done" and "Part" name
  the pull requests that built it, in the iced client; a docs pull request updates them.

## New

### Calls

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B1 | Keep mic and camera choice between calls; join muted or camera off | Every join starts with both on | Element +45: [call#2836](https://github.com/element-hq/element-call/issues/2836), [call#3737](https://github.com/element-hq/element-call/issues/3737), [x-android#5494](https://github.com/element-hq/element-x-android/issues/5494); [Zoom](https://its.weill.cornell.edu/sites/default/files/guides/how_to_set_your_default_video_setting_to_off.pdf) | S | 1 | Done: #1188 |
| B2 | Remember each person's call volume | Forgotten when the call ends | Element +23: [call#3594](https://github.com/element-hq/element-call/issues/3594), [web#20626](https://github.com/element-hq/element-web/issues/20626) | S | 1 | Done: #1136 |
| B3 | Soundboard: short sounds everyone in the call hears, with a volume slider | None | Element +15: [call#3751](https://github.com/element-hq/element-call/issues/3751); [Discord](https://support.discord.com/hc/articles/12612888127767) | M | 1 | Done: #1225, #1446. Can be mixed into the mic track |
| B4 | Deafen: silence everyone and my mic in one press, shown to others | None | Element +11: [call#3070](https://github.com/element-hq/element-call/issues/3070), [web#12650](https://github.com/element-hq/element-web/issues/12650), [meta#3207](https://github.com/element-hq/element-meta/issues/3207); [Discord](https://support.discord.com/hc/en-us/articles/217083547) | S | 1 | Done: #1135, #1449. Showing it needs a call event |
| B5 | Warn me when I talk while muted, or my mic is silent or noisy | None | Element +3: [call#1205](https://github.com/element-hq/element-call/issues/1205), [call#146](https://github.com/element-hq/element-call/issues/146), [call#3387](https://github.com/element-hq/element-call/issues/3387); [Zoom](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0061222) | M | 1 | Done: #1283, #1384, #1509 |
| B6 | Mute and deafen keys that work while a game has focus | Keys work only in Photon | [Discord](https://support.discord.com/hc/en-us/articles/217083547); [Zoom](https://www.washington.edu/accesstech/meetings/zoom/shortcuts/) | M | 1 | Done: #1383. Shares global shortcuts with C7 |
| B7 | Keep the screen awake during a call | None | Element +0: [web#19697](https://github.com/element-hq/element-web/issues/19697) | S | 1 | Done: #1113. Desktop idle inhibit |
| B8 | Record a call on this computer, with a notice to everyone | None | Element +19: [call#283](https://github.com/element-hq/element-call/issues/283), [call#789](https://github.com/element-hq/element-call/issues/789); [Zoom](https://zapier.com/blog/zoom-recording.md); [Teams](https://learn.microsoft.com/en-us/answers/questions/5777942/teams-meeting-recording) | L | 2 | Done: #1295. Notice is a custom call event |
| B9 | Moderators ask to mute, or remove, someone from a call | None | Element +13: [call#124](https://github.com/element-hq/element-call/issues/124), [call#112](https://github.com/element-hq/element-call/issues/112), [call#239](https://github.com/element-hq/element-call/issues/239); [Discord](https://adigitalboom.com/guides/how-to-mute-someone-on-discord/); [Zoom](https://services.css.edu/TDClient/354/Portal/KB/Article/16978/Host-Controls); [Teams](https://support.microsoft.com/en-US/teams/free/meetings/meeting-roles-and-options-in-microsoft-teams-free) | M | 2 | Done: #1468 asks to mute, #1519 takes out, both between Photon clients; forced mute needs the media server |
| B10 | Give the call the whole window | One tile can go full screen | Element +12: [call#1582](https://github.com/element-hq/element-call/issues/1582), [web#23610](https://github.com/element-hq/element-web/issues/23610), [web#30342](https://github.com/element-hq/element-web/issues/30342); [Zoom](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0061222) | S | 2 | Done: #1149 |
| B11 | Even out loudness between people | Per-person volume by hand | Element +9: [web#20626](https://github.com/element-hq/element-web/issues/20626), [call#1349](https://github.com/element-hq/element-call/issues/1349) | M | 2 | Done: #1177 |
| B12 | Arrange tiles: reorder, pin several, hide my own view or people without video | One pinned tile | Element +7: [call#3259](https://github.com/element-hq/element-call/issues/3259), [web#18262](https://github.com/element-hq/element-web/issues/18262), [call#1634](https://github.com/element-hq/element-call/issues/1634); [Zoom](https://www.zoom.com/en/accessibility/); [Teams](https://support.microsoft.com/topic/95aaeaf8-0f22-46cf-a6f9-34ca9b04a1b2) | M | 2 | Done: #1218, #1388, #1448 |
| B13 | Live connection stats and a quality mark per person | Diagnostics file and telemetry only | Element +7: [web#11511](https://github.com/element-hq/element-web/issues/11511), [call#227](https://github.com/element-hq/element-call/issues/227), [call#916](https://github.com/element-hq/element-call/issues/916); [Discord](https://support.discord.com/hc/en-us/articles/25968222946071) | M | 2 | Part: #1172, #1305. Everyone at once: #1320. Quality data from the media server |
| B14 | Sounds and pop-ups for mute, dropped calls and ended shares | Join, leave, mention and ring sounds | Element +7: [call#3607](https://github.com/element-hq/element-call/issues/3607), [call#1126](https://github.com/element-hq/element-call/issues/1126), [meta#2869](https://github.com/element-hq/element-meta/issues/2869); [Discord](https://support.discord.com/hc/en-us/articles/215253258) | S | 2 | Done: #1157 |
| B15 | Overlay in games showing who is in the call and talking | None | Element +6: [web#32395](https://github.com/element-hq/element-web/issues/32395); [Discord](https://www.pcgamer.com/software/discord-drops-big-update-with-completely-new-in-game-overlay-and-new-dark-themes-for-the-desktop-client) | L | 2 | Done: #1516. Needs a desktop with wlr-layer-shell |
| B16 | Live captions, made on this computer | None | Element +4: [call#628](https://github.com/element-hq/element-call/issues/628); [Zoom](https://www.bu.edu/tech/services/cccs/collaboration/online/zoom/getting-started/automated-captions); [Teams](https://learn.microsoft.com/en-au/microsoftTeams/meeting-transcription-captions) | L | 2 | Done: #1544. Local speech model |
| B17 | Scheduled calls and events with replies and reminders | None | Element +0: [meta#295](https://github.com/element-hq/element-meta/issues/295); [Discord](https://zapier.com/blog/how-to-add-a-discord-calendar/); [Zoom](https://www.zoom.com/en/blog/zoom-101-scheduling-your-zoom-meetings/); [Teams](https://support.microsoft.com/en-us/office/manage-your-teams-calendar-46ef12a4-0aaf-45ae-91a8-b3315d69f64d) | L | 2 | Done: #1499, #1526. Sent as a message, so any client reads it |
| B18 | Check that the people in a call are verified | Device verification, no per-call view | [Discord](https://support.discord.com/hc/en-us/articles/25968222946071); [Zoom](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0061222) | M | 2 | Done: #1279. Cross-signing of call devices |
| B19 | Invite people into a running call with a join card or link | A call line in the chat | [Discord](https://discord.com/blog/discord-patch-notes-june-4-2026); [Zoom](https://WWW.zoom.com/en/products/virtual-meetings/support/inviting-others-to-a-meeting/) | M | 2 | Done: #1289, #1518 |
| B20 | Low light fix and soft focus for the camera | Background blur and replacement | [Zoom](https://comsupport.fau.edu/kb/articles/zoom-features-enhancing-your-video-in-zoom); [Teams](https://support.microsoft.com/office/manage-your-device-settings-in-microsoft-teams-6245254d-1d1f-4c71-9286-67f053acb49f) | M | 2 | Done: #1321, #1467 |
| B21 | Guests join from a browser link without an account | None | Element +8: [call#940](https://github.com/element-hq/element-call/issues/940), [call#174](https://github.com/element-hq/element-call/issues/174), [call#4055](https://github.com/element-hq/element-call/issues/4055); [Zoom](https://community.zoom.com/meetings-2/how-do-i-join-a-meeting-on-browser-without-app-82403); [Teams](https://www.uvm.edu/it/kb/article/teams-meeting-as-guest/) | L | 3 | Server must allow guest accounts |
| B22 | End a direct call when the other person leaves | None | Element +4: [x-android#3933](https://github.com/element-hq/element-x-android/issues/3933) | S | 3 | Done: #1195 |
| B23 | Watch a video together with shared playback controls | Screen share only | Element +2: [call#2156](https://github.com/element-hq/element-call/issues/2156); [Discord](https://discord.com/blog/server-activities-games-voice-watch-together) | L | 3 | Done: #1552. Custom messages between the devices in the call; no widgets |
| B24 | Call roles and a listen-only stage | None | [Discord](https://support.discord.com/hc/articles/1500005513722); [Zoom](https://services.css.edu/TDClient/354/Portal/KB/Article/16978/Host-Controls); [Teams](https://support.microsoft.com/en-US/teams/free/meetings/meeting-roles-and-options-in-microsoft-teams-free) | L | 3 | Done: #1554. Room state; the apps in the call keep to it, not the media server |
| B25 | Split a call into breakout rooms with a timer | None | [Zoom](https://andrews.edu/dlithelpdesk/kb/faq.php?id=599); [Teams](https://lead.mic.ul.ie/other-features-in-ms-teams/how-to-create-breakout-rooms-during-a-meeting-ms-teams) | L | 3 | Done: #1606. Room state; everybody stays in the one call |
| B26 | Video filters and frames | None | [Zoom](https://comsupport.fau.edu/kb/articles/zoom-features-enhancing-your-video-in-zoom); [Teams](https://support.microsoft.com/en-us/teams/meetings/apply-video-filters-in-microsoft-teams-meetings) | M | 3 | Done: #1508 |
| B27 | Waiting room and call lock | None | [Zoom](https://www.dpo.uab.edu/ctl/learning-technologies/guides/zoom-security-managing-participants); [Teams](https://support.microsoft.com/teams/meetings/using-the-lobby-in-microsoft-teams-meetings) | L | 3 | Done: #1550. Other apps in the call still hand out their keys |
| B28 | Cancel echo from all computer sound | Only Photon's own sound | [Discord](https://discord.com/blog/discord-update-september-25-2026) | M | 3 | Done: #1502 |
| B29 | Join one call from two devices without echo | No join-as-second-device step | [Teams](https://support.microsoft.com/teams/meetings/join-a-microsoft-teams-meeting-on-a-second-device) | M | 3 | Done: #1382 |
| B30 | Lower other apps while people speak | None | [Discord](https://www.howtogeek.com/662101/how-to-enable-push-to-talk-in-discord/) | M | 3 | Done: #1496 |
| B31 | Place voices left and right to match their tiles | None | [Teams](https://support.microsoft.com/en-us/topic/547b5f81-1825-4ee1-a1cf-f02e12db4fdb) | M | 3 | Done: #1286 |
| B32 | Priority speaker lowers others while talking | None | [Discord](https://support.discord.com/hc/da/articles/360011876531-Setting-up-Priority-Speaker) | M | 3 | Done: #1517. Each listener's own choice |
| B33 | Rejoin a direct call after restarting the app | Reconnects a lost link only | [Discord](https://discord.com/blog/discord-patch-notes-august-4-2026) | S | 3 | Done: #1234 |
| B34 | Set a topic or status on a call | None | [Discord](https://support.discord.com/hc/nl/community/posts/19872005522583-Swap-voice-text-and-change-status) | S | 3 | Done: #1447. Custom state event |
| B35 | Show how long the call has run | None | [Zoom](https://teamdynamix.umich.edu/TDClient/30/Portal/KB/PrintArticle?ID=10183) | S | 3 | Done: #1230 |
| B36 | Confirm before starting a call that rings others | None | Element +0: [web#17262](https://github.com/element-hq/element-web/issues/17262) | S | 3 | Done: #1445. After C1 |
| B37 | Say why a tile has no picture or sound | Not checked | Element +0: [call#1050](https://github.com/element-hq/element-call/issues/1050), [call#1251](https://github.com/element-hq/element-call/issues/1251), [call#2331](https://github.com/element-hq/element-call/issues/2331) | M | 3 | Done: #1255 |

### Screen sharing

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B38 | Draw and point on a shared screen | None | Element +6: [call#634](https://github.com/element-hq/element-call/issues/634), [meta#2816](https://github.com/element-hq/element-meta/issues/2816); [Zoom](https://answers.uillinois.edu/124856); [Teams](https://support.microsoft.com/office/use-annotation-while-sharing-your-screen-in-microsoft-teams-876ba527-7112-437e-b410-5aec7363c473) | L | 2 | Done: #1479 |
| B39 | Pause a share and resume it | None | [Teams](https://windowsreport.com/microsoft-teams-december-2026-update-brings-major-ai-and-security-improvements/) | S | 2 | Done: #1228. Teams support is reported, not confirmed |
| B40 | See who is watching my share | None | [Discord](https://discord.com/blog/discord-patch-notes-october-6-2026) | S | 2 | Done: #1322. Custom call data |
| B41 | Let someone control my shared screen, after I approve | None | Element +18: [meta#1210](https://github.com/element-hq/element-meta/issues/1210), [call#898](https://github.com/element-hq/element-call/issues/898); [Zoom](https://uio.no/english/services/it/phone-chat-videoconf/zoom/help/remote-control.html); [Teams](https://uwm.edu/technology/?p=9006) | L | 3 | Done: #1534. OS input injection; encrypted data channel |
| B42 | Put my camera over the shared screen or slides | OBS share as a workaround | [Zoom](https://management.buffalo.edu/content/dam/mgt/Internal/Faculty-Resources/Documents/Using-Slides-Virtual-Background-Zoom.pdf); [Teams](https://support.microsoft.com/en-us/office/engage-your-audience-with-presenter-modes-a3599bcb-bb35-4e9c-8dbb-72775eb91e04) | L | 3 | Done: #1504. The viewer places it |
| B43 | Preview a share before watching it | A Watch prompt | [Discord](https://discord.com/blog/discord-patch-notes-february-4-2026) | M | 3 | Done: #1456 |
| B44 | Share only a chosen part of the screen | Monitor or window | [Zoom](https://www.usu.edu/academic-support/technology/zoom/share-screen) | M | 3 | Done: #1406 |
| B45 | Share sound only, with no picture | Sound travels with a share | [Zoom](https://www.usu.edu/academic-support/technology/zoom/share-screen) | S | 3 | Done: #1394 |
| B46 | Show a second camera as a share | OBS share as a workaround | [Zoom](https://www.usu.edu/academic-support/technology/zoom/share-screen) | M | 3 | Done: #1495 |

### Messages and composer

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B47 | Click a reply's quote to jump to the original, then back | Quote is plain text | Element +14: [x-android#1472](https://github.com/element-hq/element-x-android/issues/1472), [x-android#2789](https://github.com/element-hq/element-x-android/issues/2789), [x-android#1369](https://github.com/element-hq/element-x-android/issues/1369); [Discord](https://support.discord.com/hc/en-us/articles/360057382374-Replies-FAQ) | S | 1 | Done: #1059 |
| B48 | See who reacted with each emoji | Count only | [Discord](https://support.discord.com/hc/en-us/articles/12102061808663) | S | 1 | Done: #1115. Data is already synced |
| B49 | Schedule a message to send later | None | Element +129: [meta#309](https://github.com/element-hq/element-meta/issues/309), [x-android#7035](https://github.com/element-hq/element-x-android/issues/7035); [Discord](https://discord.com/blog/discord-patch-notes-november-9-2026); [Zoom](https://services.gvsu.edu/TDClient/60/Portal/KB/Article/19006/Zoom-Team-Chat); [Teams](https://support.microsoft.com/en-US/teams/chat/use-commands-in-microsoft-teams) | M | 2 | Done: #1433. MSC4140; encryption keys may change before it sends |
| B50 | Save messages, list them later and set a reminder | None | Element +64: [meta#319](https://github.com/element-hq/element-meta/issues/319), [meta#2403](https://github.com/element-hq/element-meta/issues/2403); [Discord](https://support.discord.com/hc/en-us/articles/26442819646999-Message-Bookmarks-and-Reminders); [Zoom](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0061883); [Teams](https://supersimple365.com/whats-new-in-microsoft-365-and-copilot-november-2026/) | M | 2 | Done: #1241, #1476. Account data |
| B51 | Quick reactions show my recent or chosen emoji | Six fixed emoji | Element +12: [x-android#4027](https://github.com/element-hq/element-x-android/issues/4027), [meta#2326](https://github.com/element-hq/element-meta/issues/2326), [meta#2886](https://github.com/element-hq/element-meta/issues/2886) | S | 2 | Done: #1229, #1444 |
| B52 | Select messages and act on them by keyboard | None | Element +12: [web#10733](https://github.com/element-hq/element-web/issues/10733), [web#19665](https://github.com/element-hq/element-web/issues/19665), [web#27063](https://github.com/element-hq/element-web/issues/27063) | M | 2 | Done: #1438 |
| B53 | Collapse very long messages | None | Element +10: [meta#1240](https://github.com/element-hq/element-meta/issues/1240), [meta#3414](https://github.com/element-hq/element-meta/issues/3414), [web#17908](https://github.com/element-hq/element-web/issues/17908) | S | 2 | Done: #1214 |
| B54 | Keep drafts after restart and mark rooms that have one | Kept in memory only | Element +4: [web#16769](https://github.com/element-hq/element-web/issues/16769), [x-android#7065](https://github.com/element-hq/element-x-android/issues/7065); [Teams](https://techcommunity.microsoft.com/blog/microsoftteamsblog/what%E2%80%99s-new-in-microsoft-teams--march-2026/4506985) | S | 2 | Done: #1211 |
| B55 | A reply on a file or picture stays a reply | Reply goes on the text only | Element +4: [x-ios#1393](https://github.com/element-hq/element-x-ios/issues/1393), [x-ios#2036](https://github.com/element-hq/element-x-ios/issues/2036) | S | 2 | Done: #1209 |
| B56 | Typing anywhere, or pasting, goes to the composer | Click the composer first | Element +0: [web#22404](https://github.com/element-hq/element-web/issues/22404), [web#26547](https://github.com/element-hq/element-web/issues/26547) | S | 2 | Done: #1206 |
| B57 | React with any text, not only emoji | Emoji picker only | Element +22: [web#19409](https://github.com/element-hq/element-web/issues/19409) | S | 3 | Done: #1245 |
| B58 | Hide or summarise deleted-message lines | Each is shown | Element +13: [x-android#4417](https://github.com/element-hq/element-x-android/issues/4417), [x-ios#2346](https://github.com/element-hq/element-x-ios/issues/2346), [meta#3148](https://github.com/element-hq/element-meta/issues/3148) | S | 3 | Done: #1281 |
| B59 | Copy several messages as a clean chat log | Text selection only | Element +12: [web#2129](https://github.com/element-hq/element-web/issues/2129), [web#19726](https://github.com/element-hq/element-web/issues/19726) | M | 3 | Done: #1262 |
| B60 | Show the typing line without moving the timeline | Not checked | Element +11: [web#16304](https://github.com/element-hq/element-web/issues/16304), [web#9809](https://github.com/element-hq/element-web/issues/9809) | S | 3 | Done: #1393 |
| B61 | Delete also removes the message's edits | Deletes the message only | Element +10: [meta#385](https://github.com/element-hq/element-meta/issues/385), [meta#398](https://github.com/element-hq/element-meta/issues/398), [web#16812](https://github.com/element-hq/element-web/issues/16812) | M | 3 | Done: #1368. No standard way to delete uploaded files |
| B62 | Auto-delete messages after a set time | None | Element +6: [x-ios#3933](https://github.com/element-hq/element-x-ios/issues/3933), [x-ios#4542](https://github.com/element-hq/element-x-ios/issues/4542) | L | 3 | Done: #1537. MSC1763; server must support it |
| B63 | Delete without confirming when Shift is held; optional reason | Not offered | Element +6: [web#22569](https://github.com/element-hq/element-web/issues/22569), [web#16286](https://github.com/element-hq/element-web/issues/16286), [x-ios#1940](https://github.com/element-hq/element-x-ios/issues/1940) | S | 3 | Done: #1260 |
| B64 | Offer a huge paste as a file, or split it | None | Element +3: [meta#1130](https://github.com/element-hq/element-meta/issues/1130), [meta#3233](https://github.com/element-hq/element-meta/issues/3233), [web#551](https://github.com/element-hq/element-web/issues/551) | S | 3 | Done: #1259 |
| B65 | Show the room name in the message box | Same text in every room | Element +3: [web#21426](https://github.com/element-hq/element-web/issues/21426), [meta#3015](https://github.com/element-hq/element-meta/issues/3015), [web#11048](https://github.com/element-hq/element-web/issues/11048) | S | 3 | Done: #1213 |
| B66 | Delete several messages at once | One at a time | Element +2: [x-android#5410](https://github.com/element-hq/element-x-android/issues/5410), [meta#2641](https://github.com/element-hq/element-meta/issues/2641), [x-android#4740](https://github.com/element-hq/element-x-android/issues/4740) | M | 3 | Done: #1372 |
| B67 | Show room and message links as named pills | Links | Element +2: [web#4677](https://github.com/element-hq/element-web/issues/4677), [x-ios#2763](https://github.com/element-hq/element-x-ios/issues/2763), [x-ios#4453](https://github.com/element-hq/element-x-ios/issues/4453) | S | 3 | Done: #1454 |
| B68 | Translate or summarise chat on this computer | None | [Discord](https://support.discord.com/hc/en-us/articles/12926016807575); [Zoom](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0061222); [Teams](https://support.microsoft.com/office/send-and-read-messages-in-teams-b29e60ec-76af-4d97-8c3c-a4e36f2b64aa) | L | 3 | Translating done: #1634. Summaries are not built: they need a model of a gigabyte or more |
| B69 | Choose whether Enter sends or adds a line | Enter sends | [Teams](https://techcommunity.microsoft.com/blog/microsoftteamsblog/what%E2%80%99s-new-in-microsoft-teams--march-2026/4506985) | S | 3 | Done: #1258 |
| B70 | Click bot commands in messages, or pick them while typing | None | Element +0: [x-android#4995](https://github.com/element-hq/element-x-android/issues/4995); [Discord](https://docs.discord.com/developers/interactions/application-commands) | M | 3 | Done: #1483 |
| B71 | Send without notifying | None | [Discord](https://releases.sh/discord) | S | 3 | Done: #1434. Empty mentions; push rules decide |
| B72 | Quote part of a message when replying | Whole message | Element +0: [meta#3417](https://github.com/element-hq/element-meta/issues/3417) | S | 3 | Done: #1337 |

### Media and files

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B73 | Upload and download progress | None | Element +17: [web#18259](https://github.com/element-hq/element-web/issues/18259), [web#32403](https://github.com/element-hq/element-web/issues/32403), [x-android#3493](https://github.com/element-hq/element-x-android/issues/3493) | S | 1 | Done: #1239 |
| B74 | Shrink large pictures and videos before sending | Sent as is | Element +27: [web#14047](https://github.com/element-hq/element-web/issues/14047), [x-android#3661](https://github.com/element-hq/element-x-android/issues/3661), [x-ios#3812](https://github.com/element-hq/element-x-ios/issues/3812) | M | 2 | Done: #1398 pictures, #1610 videos |
| B75 | Collapse or hide picture previews | None | Element +12: [web#22113](https://github.com/element-hq/element-web/issues/22113), [web#16935](https://github.com/element-hq/element-web/issues/16935), [web#22114](https://github.com/element-hq/element-web/issues/22114) | S | 2 | Done: #1232 |
| B76 | Open a download, or show it in its folder | Saves the file | Element +6: [web#18112](https://github.com/element-hq/element-web/issues/18112), [web#32188](https://github.com/element-hq/element-web/issues/32188), [web#32342](https://github.com/element-hq/element-web/issues/32342) | S | 2 | Done: #1226 |
| B77 | Right-click a picture to copy, save or open it | Viewer only | Element +1: [web#18109](https://github.com/element-hq/element-web/issues/18109), [meta#3269](https://github.com/element-hq/element-meta/issues/3269) | S | 2 | Done: #1223 |
| B78 | Send large files directly between people | Server upload limit | Element +26: [meta#1046](https://github.com/element-hq/element-meta/issues/1046) | L | 3 | Done: #1631. No relay, so not between every two networks |
| B79 | Save received pictures and videos to a folder automatically | Save one at a time | Element +14: [x-android#4458](https://github.com/element-hq/element-x-android/issues/4458), [x-android#4517](https://github.com/element-hq/element-x-android/issues/4517), [meta#3301](https://github.com/element-hq/element-meta/issues/3301) | S | 3 |  |
| B80 | Record and send a short video or screen clip | None | Element +4: [meta#3373](https://github.com/element-hq/element-meta/issues/3373); [Zoom](https://services.gvsu.edu/TDClient/60/Portal/KB/Article/18850/Zoom-Chat-Compose-with-Formatting-Add-Files-and-More); [Teams](https://support.microsoft.com/en-us/teams/chat/record-a-video-or-audio-clip-in-microsoft-teams) | M | 3 | Done: #1592 |
| B81 | Draw on, crop or rotate a picture before sending | None | Element +4: [x-android#5048](https://github.com/element-hq/element-x-android/issues/5048), [x-android#5585](https://github.com/element-hq/element-x-android/issues/5585), [web#23388](https://github.com/element-hq/element-web/issues/23388) | M | 3 | Done: #1339 |
| B82 | Capture part of the screen and send it | Paste a screenshot | Element +2: [web#3455](https://github.com/element-hq/element-web/issues/3455); [Zoom](https://services.gvsu.edu/TDClient/60/Portal/KB/Article/18850/Zoom-Chat-Compose-with-Formatting-Add-Files-and-More) | M | 3 | Done: #1340. Screen capture portal |
| B83 | Keep the last moments of a shared game as a clip | None | [Discord](https://support.discord.com/hc/en-us/articles/16861982215703) | L | 3 | Done: #1562. Own share only |
| B84 | Preview text and code files in chat | File line | [Discord](https://discord.com/blog/discord-patch-notes-november-9-2026) | M | 3 | Done: #1293 |
| B85 | Queue files to send when back online | Text queues; files not checked | Element +0: [x-ios#4590](https://github.com/element-hq/element-x-ios/issues/4590) | M | 3 | Done: #1377. SDK media send queue |

### Rooms and spaces

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B86 | Hide the space rail | Always shown | Element +51: [web#18898](https://github.com/element-hq/element-web/issues/18898) | S | 2 | Done: #1210 |
| B87 | Quick switcher ranks unread and habits first and finds people | Finds rooms | Element +25: [web#20635](https://github.com/element-hq/element-web/issues/20635), [web#21710](https://github.com/element-hq/element-web/issues/21710), [web#14981](https://github.com/element-hq/element-web/issues/14981); [Discord](https://support.discord.com/hc/en-us/articles/115000070311) | S | 2 | Done: #1052 and #1533 people, #1584 order |
| B88 | Invite link or QR code that lands someone in a room | Invite by ID | Element +19: [meta#1426](https://github.com/element-hq/element-meta/issues/1426), [meta#340](https://github.com/element-hq/element-meta/issues/340), [x-android#5289](https://github.com/element-hq/element-x-android/issues/5289); [Discord](https://support.discord.com/hc/en-us/articles/208866998) | M | 2 | Done: #1312, #1541. Expiry is not in Matrix |
| B89 | Start a group direct chat with several people | One person; or make a room | Element +2: [x-android#237](https://github.com/element-hq/element-x-android/issues/237), [x-android#4025](https://github.com/element-hq/element-x-android/issues/4025), [x-ios#713](https://github.com/element-hq/element-x-ios/issues/713); [Discord](https://support.discord.com/hc/en-us/articles/223657667) | M | 2 | Done: #1367 |
| B90 | Forum rooms where each post is a thread | None | Element +27: [meta#334](https://github.com/element-hq/element-meta/issues/334), [meta#209](https://github.com/element-hq/element-meta/issues/209), [meta#3122](https://github.com/element-hq/element-meta/issues/3122); [Discord](https://support.discord.com/hc/en-us/articles/6208479917079) | L | 3 | No Matrix room type; custom |
| B91 | Close the open room so nothing is marked read | Not checked | Element +18: [web#16691](https://github.com/element-hq/element-web/issues/16691), [web#23369](https://github.com/element-hq/element-web/issues/23369), [web#19553](https://github.com/element-hq/element-web/issues/19553) | S | 3 | Done: #1294 |
| B92 | One key to the next unread DM or mention | Next unread room | Element +18: [web#21876](https://github.com/element-hq/element-web/issues/21876), [web#18612](https://github.com/element-hq/element-web/issues/18612), [web#15636](https://github.com/element-hq/element-web/issues/15636) | S | 3 | Done: #1412 |
| B93 | Jump from a room to its spaces | None | Element +15: [web#16207](https://github.com/element-hq/element-web/issues/16207), [web#19147](https://github.com/element-hq/element-web/issues/19147), [web#23260](https://github.com/element-hq/element-web/issues/23260) | S | 3 | Done: #1302 |
| B94 | Show progress while joining a big room | Not checked | Element +15: [meta#1383](https://github.com/element-hq/element-meta/issues/1383) | S | 3 | Done: #1303 |
| B95 | Switch spaces by keyboard | Mouse | Element +9: [web#17128](https://github.com/element-hq/element-web/issues/17128), [web#21234](https://github.com/element-hq/element-web/issues/21234), [x-ios#5006](https://github.com/element-hq/element-x-ios/issues/5006) | S | 3 | Done: #1452 |
| B96 | Bridged chats look like normal direct chats | Bot shows as a member | Element +6: [x-android#3522](https://github.com/element-hq/element-x-android/issues/3522), [meta#1288](https://github.com/element-hq/element-meta/issues/1288), [x-ios#5093](https://github.com/element-hq/element-x-ios/issues/5093) | S | 3 | Done: #1366 |
| B97 | Back and forward through visited rooms | Next and previous room | Element +0: [web#28400](https://github.com/element-hq/element-web/issues/28400), [x-ios#4159](https://github.com/element-hq/element-x-ios/issues/4159); [Discord](https://discord.com/blog/discord-update-march-24-2026-changelog) | S | 3 | Done: #1207 |
| B98 | Group spaces into folders on the rail | None | [Discord](https://www.engadget.com/2019-07-25-discord-server-folders.html) | M | 3 | Done: #1376, kept on this computer. Account data |
| B99 | Keep a notice, with the reason, when removed from a room | Not checked | Element +0: [x-ios#2292](https://github.com/element-hq/element-x-ios/issues/2292) | S | 3 | Done: #1296 |

### Notifications

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B100 | Inbox of mentions, replies and reactions to me, across rooms | Room badges and next-unread keys | Element +27: [web#9792](https://github.com/element-hq/element-web/issues/9792), [meta#3067](https://github.com/element-hq/element-meta/issues/3067), [web#20308](https://github.com/element-hq/element-web/issues/20308); [Discord](https://discord.com/blog/discord-patch-notes-december-14-2026); [Teams](https://support.microsoft.com/en-us/article/manage-notifications-in-teams-1cc31834-5fe5-412b-8edb-43fecc78413d) | M | 1 | Part: #1131 mentions, #1181 reactions; replies are left. Local index for encrypted rooms |
| B101 | Silence pop-ups while sharing my screen or in a call | Do Not Disturb by hand | Element +2: [web#16926](https://github.com/element-hq/element-web/issues/16926), [web#9615](https://github.com/element-hq/element-web/issues/9615); [Teams](https://support.microsoft.com/en-US/teams/meetings/mute-notifications-during-a-meeting-in-microsoft-teams) | S | 1 | Done: #1106 |
| B102 | Choose my own notification and ringtone sounds | Built-in sounds, on or off | Element +181: [web#5891](https://github.com/element-hq/element-web/issues/5891), [web#20286](https://github.com/element-hq/element-web/issues/20286), [web#12360](https://github.com/element-hq/element-web/issues/12360) | M | 2 | Done: #1144 |
| B103 | Follow the system's Do Not Disturb, sounds included | Only Photon's own | Element +37: [web#32383](https://github.com/element-hq/element-web/issues/32383), [x-ios#1089](https://github.com/element-hq/element-x-ios/issues/1089) | S | 2 | Done: #1139. Depends on each desktop |
| B104 | Click a notification to open the message itself | Opens the room | Element +6: [web#9119](https://github.com/element-hq/element-web/issues/9119), [x-ios#4790](https://github.com/element-hq/element-x-ios/issues/4790) | S | 2 | Done: #1122 |
| B105 | Reply or mark read from the notification | Open only | Element +1: [web#20548](https://github.com/element-hq/element-web/issues/20548), [web#22476](https://github.com/element-hq/element-web/issues/22476) | M | 2 | Done: #1159 mark read, #1507 reply. Desktop support varies |
| B106 | Scheduled quiet hours | None | [Teams](https://support.microsoft.com/teams/platform/quiet-time-in-microsoft-teams-for-mobile-devices) | S | 2 | Done: #1153 |
| B107 | Tell me when a chosen person comes online | None | [Discord](https://discord.com/blog/discord-update-september-25-2026) | S | 3 | Done: #1204. Needs server presence |

### People

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B108 | Show the game I am playing, with a privacy switch | Status set by hand | [Discord](https://support.discord.com/hc/en-us/articles/7931156448919) | M | 1 | Done: #1193, Steam games. MSC4426 status; process detection |
| B109 | Friends list apart from rooms | None | Element +60: [meta#341](https://github.com/element-hq/element-meta/issues/341); [Discord](https://support.discord.com/hc/en-us/articles/217674288-Friends-List-101) | M | 2 | Done: #1435. No Matrix type; account data |
| B110 | Add a message when inviting | None | Element +2: [web#17035](https://github.com/element-hq/element-web/issues/17035) | S | 3 |  |
| B111 | Named roles that can be mentioned | Admin, Moderator, Member | [Discord](https://discord.com/blog/discord-update-march-24-2026-changelog); [Teams](https://support.microsoft.com/en-us/office/using-tags-in-teams-667bd56f-32b8-4118-9a0b-56807c96d91e) | L | 3 | Done: #1560. Custom room state |
| B112 | Join or invite into a game from chat, with game details | None | [Discord](https://docs.discord.com/developers/platform/rich-presence) | L | 3 | Done: #1573. Steam games only |
| B113 | Out-of-office status with dates | Status by hand | [Teams](https://www.windowscentral.com/youll-soon-be-able-schedule-out-office-hours-microsoft-teams) | S | 3 | Done: #1292. Client timer |
| B114 | Show music I am listening to and linked game accounts | None | [Discord](https://support.discord.com/hc/articles/360000167212) | M | 3 | Part: #1411 music; game accounts are left. Custom profile fields |
| B115 | Time out a member for a while | None | [Discord](https://support.discord.com/hc/en-us/articles/4413305239191) | M | 3 | Done: #1527. Power level change, undone by a client |

### Privacy and security

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B116 | Show key backup state and restore progress, and explain it | Set up and restore only | Element +31: [meta#1534](https://github.com/element-hq/element-meta/issues/1534), [meta#1886](https://github.com/element-hq/element-meta/issues/1886), [web#9198](https://github.com/element-hq/element-web/issues/9198) | S | 2 | Done: #1313 |
| B117 | Ask again for keys of messages that will not decrypt | Says why it failed | Element +1: [meta#123](https://github.com/element-hq/element-meta/issues/123), [web#25980](https://github.com/element-hq/element-web/issues/25980) | M | 2 | Done: #1275 |
| B118 | Streamer mode: hide personal details and silence alerts | None | [Discord](https://support.discord.com/hc/en-us/articles/218485407) | M | 2 | Done: #1197 |
| B119 | New members can read earlier encrypted history | Not enabled | Element +0: [x-ios#1842](https://github.com/element-hq/element-x-ios/issues/1842) | M | 2 | Done: #1353. MSC4268; SDK support to confirm |
| B120 | Connect through a proxy or Tor | No setting | Element +59: [web#32407](https://github.com/element-hq/element-web/issues/32407), [meta#200](https://github.com/element-hq/element-meta/issues/200), [x-android#2089](https://github.com/element-hq/element-x-android/issues/2089) | M | 3 | Done: #1347 |
| B121 | Trust a private certificate authority or client certificate | No setting | Element +43: [x-android#3463](https://github.com/element-hq/element-x-android/issues/3463), [web#32410](https://github.com/element-hq/element-web/issues/32410), [meta#1840](https://github.com/element-hq/element-meta/issues/1840) | M | 3 | Done: #1458 |
| B122 | Encrypt room names, topics, pictures and reactions | Messages and calls only | Element +16: [meta#1838](https://github.com/element-hq/element-meta/issues/1838), [meta#1214](https://github.com/element-hq/element-meta/issues/1214), [meta#2075](https://github.com/element-hq/element-meta/issues/2075) | L | 3 | MSC4362 |
| B123 | Lock Photon with a PIN | None | Element +9: [web#3777](https://github.com/element-hq/element-web/issues/3777), [x-android#6031](https://github.com/element-hq/element-x-android/issues/6031), [meta#3358](https://github.com/element-hq/element-meta/issues/3358) | M | 3 | Done: #1298 |
| B124 | Say why verification failed and what to do next | Not checked | Element +5: [web#13431](https://github.com/element-hq/element-web/issues/13431), [web#32319](https://github.com/element-hq/element-web/issues/32319), [web#11411](https://github.com/element-hq/element-web/issues/11411) | S | 3 | Done: #1276 |

### The app

| # | Feature | Photon today | Wanted by | Size | Priority | Notes |
|---|---|---|---|---|---|---|
| B125 | Use several accounts at once | One account | Element +70: [x-android#190](https://github.com/element-hq/element-x-android/issues/190), [x-ios#4525](https://github.com/element-hq/element-x-ios/issues/4525); [Teams](https://techcommunity.microsoft.com/blog/microsoftteamsblog/what%E2%80%99s-new-in-microsoft-teams--march-2026/4506985) | L | 2 | Done: #1480, #1494 |
| B126 | Open a room or thread in its own window | Only shares pop out | Element +7: [web#34363](https://github.com/element-hq/element-web/issues/34363), [web#32316](https://github.com/element-hq/element-web/issues/32316), [meta#343](https://github.com/element-hq/element-meta/issues/343); [Teams](https://support.microsoft.com/en-US/teams/chat/use-commands-in-microsoft-teams) | M | 2 | Part: #1535 a thread; a whole room is left |
| B127 | Change or turn off sender name colours | Fixed colours | Element +38: [meta#2046](https://github.com/element-hq/element-meta/issues/2046), [meta#1559](https://github.com/element-hq/element-meta/issues/1559), [web#13102](https://github.com/element-hq/element-web/issues/13102) | S | 3 | Done: #1216 |
| B128 | Keep history offline with retention and backup | Local cache | Element +17: [meta#1379](https://github.com/element-hq/element-meta/issues/1379), [meta#1388](https://github.com/element-hq/element-meta/issues/1388) | L | 3 | Part: #1566 how far back; no backup |
| B129 | Export or sync settings to another computer | None | Element +9: [web#8717](https://github.com/element-hq/element-web/issues/8717), [web#4385](https://github.com/element-hq/element-web/issues/4385), [web#22021](https://github.com/element-hq/element-web/issues/22021) | M | 3 | Done: #1236, through a file. Account data |
| B130 | Plugins that extend the app | None | Element +6: [web#20669](https://github.com/element-hq/element-web/issues/20669) | L | 3 | Sandboxed plugin host |
| B131 | Search settings | None | Element +5: [web#9592](https://github.com/element-hq/element-web/issues/9592) | S | 3 | Done: #1200 |
| B132 | Set a chat background | None | Element +5: [meta#2681](https://github.com/element-hq/element-meta/issues/2681), [web#18691](https://github.com/element-hq/element-web/issues/18691), [x-android#3837](https://github.com/element-hq/element-x-android/issues/3837) | S | 3 | Done: #1267 |
| B133 | Read messages aloud | None | Element +3: [web#19149](https://github.com/element-hq/element-web/issues/19149); [Discord](https://support.discord.com/hc/en-us/articles/1500010454681); [Teams](https://support.microsoft.com/office/send-and-read-messages-in-teams-b29e60ec-76af-4d97-8c3c-a4e36f2b64aa) | M | 3 | Done: #1309. System speech service |
| B134 | Show shortcuts in tooltips and search the list | A shortcuts list | Element +3: [web#14172](https://github.com/element-hq/element-web/issues/14172), [web#19494](https://github.com/element-hq/element-web/issues/19494) | S | 3 | Done: #1202 |

## Extras for planned rows

Details that could go into a row of [parity.md](parity.md) when it is built. Ids are from that
table. At most five per row.

| Row | Extra | Wanted by |
|---|---|---|
| C1 | Call history, missed calls and call back | Element +6: [meta#3251](https://github.com/element-hq/element-meta/issues/3251), [x-android#5899](https://github.com/element-hq/element-x-android/issues/5899), [meta#3342](https://github.com/element-hq/element-meta/issues/3342); [Teams](https://support.microsoft.com/en-us/office/get-to-know-the-calling-experience-in-teams-5c71cfd7-0553-4816-aa35-1fdae1ba2365) |
| C1 | Choose the ringtone and a separate ringing speaker | Element +8: [web#16250](https://github.com/element-hq/element-web/issues/16250), [x-android#7818](https://github.com/element-hq/element-x-android/issues/7818), [call#4252](https://github.com/element-hq/element-call/issues/4252); [Teams](https://support.microsoft.com/office/manage-your-device-settings-in-microsoft-teams-6245254d-1d1f-4c71-9286-67f053acb49f) |
| C1 | Caller hears ringback and sees whether it rings | Element +0: [x-android#7325](https://github.com/element-hq/element-x-android/issues/7325), [x-android#7682](https://github.com/element-hq/element-x-android/issues/7682) |
| C1 | Timeline entry saying who called and for how long | Element +0: [meta#2941](https://github.com/element-hq/element-meta/issues/2941) |
| C4 | Preview the camera background before others see it | Element +0: [call#4473](https://github.com/element-hq/element-call/issues/4473) |
| C5 | Show the order in which hands were raised | [Teams](https://support.microsoft.com/office/a8323a40-3d07-4129-934b-305370a36e21) |
| C5 | Mute one person's reactions for me | Element +0: [call#3766](https://github.com/element-hq/element-call/issues/3766) |
| C7 | Short release delay so the last word is not cut off | Element +1: [call#3964](https://github.com/element-hq/element-call/issues/3964) |
| C9 | Choose smooth motion or sharp detail for a share | [Zoom](https://mitchellhamline.edu/technology/knowledge-base/stream-a-video-clip-in-zoom) |
| C10 | Pop out any camera or the whole call, staying on top | [Discord](https://discord.com/blog/discord-patch-notes-april-6-2026); [Zoom](https://buselrn.ucd.ie/managing-views-in-zoom/); [Teams](https://petri.com/microsoft-teams-meetings-pop-out-shared-content/) |
| C10 | Button in chat that returns to the call | Element +0: [web#22382](https://github.com/element-hq/element-web/issues/22382), [x-android#3136](https://github.com/element-hq/element-x-android/issues/3136) |
| M1 | Live preview of formatting while typing, which can be turned off | Element +37: [meta#1189](https://github.com/element-hq/element-meta/issues/1189), [meta#1569](https://github.com/element-hq/element-meta/issues/1569), [web#28817](https://github.com/element-hq/element-web/issues/28817) |
| M1 | Make custom link schemes clickable | Element +18: [web#15018](https://github.com/element-hq/element-web/issues/15018), [web#8875](https://github.com/element-hq/element-web/issues/8875), [web#3077](https://github.com/element-hq/element-web/issues/3077) |
| M1 | Enter adds a line inside code blocks | Element +13: [web#9133](https://github.com/element-hq/element-web/issues/9133) |
| M1 | Code highlighting and tables | Element +7: [x-ios#1416](https://github.com/element-hq/element-x-ios/issues/1416), [x-android#7491](https://github.com/element-hq/element-x-android/issues/7491), [x-ios#3671](https://github.com/element-hq/element-x-ios/issues/3671); [Discord](https://support.discord.com/hc/en-us/articles/210298617) |
| M1 | Warn when link text hides another address | Element +6: [web#22875](https://github.com/element-hq/element-web/issues/22875) |
| M2 | Cancel a message while it is still sending | Element +6: [meta#1345](https://github.com/element-hq/element-meta/issues/1345) |
| M2 | Say why a send failed | Element +0: [x-ios#2854](https://github.com/element-hq/element-x-ios/issues/2854), [x-ios#4943](https://github.com/element-hq/element-x-ios/issues/4943) |
| M3 | Option to show thread replies in the main timeline | Element +103: [meta#1090](https://github.com/element-hq/element-meta/issues/1090) |
| M3 | Mute, follow or close a thread (MSC4306) | Element +21: [meta#2884](https://github.com/element-hq/element-meta/issues/2884), [meta#2686](https://github.com/element-hq/element-meta/issues/2686), [meta#2766](https://github.com/element-hq/element-meta/issues/2766); [Zoom](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0061883); [Teams](https://techcommunity.microsoft.com/blog/MicrosoftTeamsBlog/getting-the-best-out-of-threads-in-microsoft-teams-channels/4459540) |
| M3 | Unread badge on the room for followed threads | Element +14: [meta#322](https://github.com/element-hq/element-meta/issues/322), [web#27470](https://github.com/element-hq/element-web/issues/27470), [web#32769](https://github.com/element-hq/element-web/issues/32769) |
| M3 | Filter the thread list to unread or mine | Element +11: [meta#2193](https://github.com/element-hq/element-meta/issues/2193), [web#23977](https://github.com/element-hq/element-web/issues/23977), [meta#3070](https://github.com/element-hq/element-meta/issues/3070) |
| M3 | Read a thread full width or beside the timeline | Element +7: [web#25310](https://github.com/element-hq/element-web/issues/25310), [web#32596](https://github.com/element-hq/element-web/issues/32596), [web#35788](https://github.com/element-hq/element-web/issues/35788) |
| M4 | Forward several messages, to several rooms, with a note | Element +49: [meta#3169](https://github.com/element-hq/element-meta/issues/3169), [web#16977](https://github.com/element-hq/element-web/issues/16977), [x-android#4362](https://github.com/element-hq/element-x-android/issues/4362); [Discord](https://support.discord.com/hc/en-us/articles/24640649961367-Message-Forwarding); [Teams](https://techcommunity.microsoft.com/blog/microsoftteamsblog/microsoft-teams-february-2026/4497206) |
| M4 | Hide the pinned banner until pins change | Element +12: [web#28183](https://github.com/element-hq/element-web/issues/28183), [web#29336](https://github.com/element-hq/element-web/issues/29336) |
| M4 | Forward picker lists recent rooms first and confirms | Element +11: [meta#2672](https://github.com/element-hq/element-meta/issues/2672), [web#17674](https://github.com/element-hq/element-web/issues/17674), [meta#715](https://github.com/element-hq/element-meta/issues/715) |
| M4 | Choose which actions show on hover | Element +5: [web#18711](https://github.com/element-hq/element-web/issues/18711), [web#20384](https://github.com/element-hq/element-web/issues/20384), [web#7187](https://github.com/element-hq/element-web/issues/7187) |
| M4 | Reports reach room moderators, with reasons | Element +1: [meta#1380](https://github.com/element-hq/element-meta/issues/1380), [meta#2060](https://github.com/element-hq/element-meta/issues/2060) |
| M6 | Playback speed | Element +17: [meta#2148](https://github.com/element-hq/element-meta/issues/2148), [x-android#2931](https://github.com/element-hq/element-x-android/issues/2931) |
| M6 | Transcribe voice messages on this computer | Element +14: [meta#650](https://github.com/element-hq/element-meta/issues/650), [meta#3249](https://github.com/element-hq/element-meta/issues/3249), [x-android#7462](https://github.com/element-hq/element-x-android/issues/7462) |
| M6 | Play consecutive voice messages | Element +3: [x-android#4618](https://github.com/element-hq/element-x-android/issues/4618), [meta#3440](https://github.com/element-hq/element-meta/issues/3440) |
| M6 | Pause and trim while recording | Element +3: [x-android#2228](https://github.com/element-hq/element-x-android/issues/2228), [x-android#2487](https://github.com/element-hq/element-x-android/issues/2487), [x-ios#5715](https://github.com/element-hq/element-x-ios/issues/5715); [Teams](https://support.microsoft.com/en-us/teams/chat/record-a-video-or-audio-clip-in-microsoft-teams) |
| M6 | Keep playing after switching rooms | Element +2: [web#18923](https://github.com/element-hq/element-web/issues/18923), [web#18151](https://github.com/element-hq/element-web/issues/18151) |
| M7 | Opt-in players for YouTube and music links | Element +37: [meta#1220](https://github.com/element-hq/element-meta/issues/1220), [meta#1269](https://github.com/element-hq/element-meta/issues/1269); [Discord](https://support.discord.com/hc/en-us/articles/25444343291031) |
| M7 | Remembered volume | Element +12: [web#18466](https://github.com/element-hq/element-web/issues/18466), [meta#2623](https://github.com/element-hq/element-meta/issues/2623), [web#23638](https://github.com/element-hq/element-web/issues/23638) |
| M7 | Stream video while it downloads | Element +6: [x-android#6436](https://github.com/element-hq/element-x-android/issues/6436), [meta#3221](https://github.com/element-hq/element-meta/issues/3221), [meta#2636](https://github.com/element-hq/element-meta/issues/2636) |
| M8 | Search and send GIFs from the composer | Element +126: [meta#321](https://github.com/element-hq/element-meta/issues/321), [x-android#4125](https://github.com/element-hq/element-x-android/issues/4125); [Discord](https://piunikaweb.com/2026/01/14/discord-gif-search-change-tenor-api-shutdown/); [Zoom](https://services.gvsu.edu/TDClient/60/Portal/KB/Article/18850/Zoom-Chat-Compose-with-Formatting-Add-Files-and-More); [Teams](https://support.microsoft.com/office/send-an-emoji-gif-or-sticker-in-teams-174248c9-e64d-4de1-9f41-3199cc0751ad) |
| M8 | Send stickers | Element +84: [x-android#4162](https://github.com/element-hq/element-x-android/issues/4162), [meta#3277](https://github.com/element-hq/element-meta/issues/3277), [meta#3289](https://github.com/element-hq/element-meta/issues/3289); [Discord](https://discord.com/blog/unleash-your-creativity-with-stickers-on-discord); [Teams](https://support.microsoft.com/office/send-an-emoji-gif-or-sticker-in-teams-174248c9-e64d-4de1-9f41-3199cc0751ad) |
| M8 | Animate only while the window is focused | Element +0: [web#18811](https://github.com/element-hq/element-web/issues/18811) |
| M9 | Polls that allow several choices | Element +63: [meta#2694](https://github.com/element-hq/element-meta/issues/2694) |
| M9 | See who voted for each answer | Element +37: [meta#2234](https://github.com/element-hq/element-meta/issues/2234), [web#28488](https://github.com/element-hq/element-web/issues/28488) |
| M9 | Launch and follow a poll from inside a call | [Zoom](https://www.cmu.edu/canvas/teachingonline/pdfs/polling-in-zoom.pdf); [Teams](https://support.microsoft.com/en-us/forms/poll-attendees-during-a-teams-meeting) |
| M9 | Easier poll writing: emoji, tab order, pinning | Element +18: [meta#533](https://github.com/element-hq/element-meta/issues/533) |
| M9 | Notify when a poll is posted | Element +0: [x-ios#5756](https://github.com/element-hq/element-x-ios/issues/5756) |
| M10 | Direct chat list shows whether my last message was read | Element +2: [web#17919](https://github.com/element-hq/element-web/issues/17919) |
| M10 | Mark a focused room read without moving the mouse | Element +1: [web#1681](https://github.com/element-hq/element-web/issues/1681) |
| M10 | List who read a message, with times | Element +0: [meta#2649](https://github.com/element-hq/element-meta/issues/2649), [meta#3380](https://github.com/element-hq/element-meta/issues/3380) |
| M11 | Filter by sender, type, date, links and files | Element +5: [meta#1156](https://github.com/element-hq/element-meta/issues/1156), [meta#2670](https://github.com/element-hq/element-meta/issues/2670); [Discord](https://support.discord.com/hc/en-us/articles/115000468588); [Teams](https://techcommunity.microsoft.com/blog/microsoftteamsblog/new-and-improved-search-results-experience-on-microsoft-teams/3035064) |
| M11 | Match parts of words and unspaced languages | Element +6: [meta#1479](https://github.com/element-hq/element-meta/issues/1479), [web#32038](https://github.com/element-hq/element-web/issues/32038), [meta#2883](https://github.com/element-hq/element-meta/issues/2883) |
| M11 | Search file names and captions, highlighting matches | Element +6: [meta#1127](https://github.com/element-hq/element-meta/issues/1127), [meta#1802](https://github.com/element-hq/element-meta/issues/1802) |
| M11 | Return to the results after opening one | Element +4: [web#17918](https://github.com/element-hq/element-web/issues/17918), [web#16788](https://github.com/element-hq/element-web/issues/16788), [web#3658](https://github.com/element-hq/element-web/issues/3658) |
| M12 | Send several pictures as one gallery | Element +15: [x-android#5225](https://github.com/element-hq/element-x-android/issues/5225), [web#35747](https://github.com/element-hq/element-web/issues/35747) |
| M12 | Mark uploads as spoiler and hide received ones until clicked | Element +19: [web#30466](https://github.com/element-hq/element-web/issues/30466), [meta#2479](https://github.com/element-hq/element-meta/issues/2479); [Discord](https://dotesports.com/general/news/how-to-spoiler-an-image-on-discord-mobile) |
| M12 | Typed text becomes the caption | Element +4: [x-android#5224](https://github.com/element-hq/element-x-android/issues/5224), [x-android#4124](https://github.com/element-hq/element-x-android/issues/4124), [meta#2978](https://github.com/element-hq/element-meta/issues/2978) |
| M12 | Rename, add more or reorder before sending | Element +2: [web#17617](https://github.com/element-hq/element-web/issues/17617), [web#28484](https://github.com/element-hq/element-web/issues/28484) |
| M12 | Picture descriptions for screen readers | Element +0: [meta#2896](https://github.com/element-hq/element-meta/issues/2896); [Discord](https://support.discord.com/hc/en-us/articles/25444343291031) |
| M13 | Open rooms at the first unread message | Element +74: [x-android#2116](https://github.com/element-hq/element-x-android/issues/2116), [meta#1548](https://github.com/element-hq/element-meta/issues/1548), [meta#2346](https://github.com/element-hq/element-meta/issues/2346) |
| M13 | Dismiss or turn off the unread line per room | Element +17: [meta#1418](https://github.com/element-hq/element-meta/issues/1418) |
| M13 | Keep the unread line until read; restore scroll position | Element +13: [x-android#2268](https://github.com/element-hq/element-x-android/issues/2268), [web#34717](https://github.com/element-hq/element-web/issues/34717), [meta#1034](https://github.com/element-hq/element-meta/issues/1034) |
| M13 | Step through unread mentions and replies | Element +5: [meta#217](https://github.com/element-hq/element-meta/issues/217), [meta#2070](https://github.com/element-hq/element-meta/issues/2070), [web#19354](https://github.com/element-hq/element-web/issues/19354) |
| M15 | Default emoji skin tone | Element +7: [web#2812](https://github.com/element-hq/element-web/issues/2812) |
| M15 | Name completion matches anywhere in the name | Element +5: [web#19592](https://github.com/element-hq/element-web/issues/19592), [web#8960](https://github.com/element-hq/element-web/issues/8960), [web#11879](https://github.com/element-hq/element-web/issues/11879) |
| M15 | Turn :name: into an emoji on the closing colon | Element +4: [web#19178](https://github.com/element-hq/element-web/issues/19178), [web#19333](https://github.com/element-hq/element-web/issues/19333), [web#22008](https://github.com/element-hq/element-web/issues/22008) |
| M15 | Personal text shortcuts | Element +3: [web#19747](https://github.com/element-hq/element-web/issues/19747) |
| M16 | The sender makes the preview, so encrypted rooms leak nothing | Element +32: [meta#1138](https://github.com/element-hq/element-meta/issues/1138), [meta#1139](https://github.com/element-hq/element-meta/issues/1139) |
| M16 | Show direct picture links as pictures | Element +10: [meta#1099](https://github.com/element-hq/element-meta/issues/1099) |
| M16 | Block domains and remove a preview | Element +6: [meta#288](https://github.com/element-hq/element-meta/issues/288), [meta#265](https://github.com/element-hq/element-meta/issues/265), [meta#2759](https://github.com/element-hq/element-meta/issues/2759); [Discord](https://gist.github.com/legowerewolf/bc0c14b72e02510e74cb2da385573432) |
| M17 | A tab listing every link shared | Element +16: [meta#1556](https://github.com/element-hq/element-meta/issues/1556), [x-ios#4439](https://github.com/element-hq/element-x-ios/issues/4439) |
| M17 | Select and download many files | Element +4: [x-android#4220](https://github.com/element-hq/element-x-android/issues/4220), [web#22916](https://github.com/element-hq/element-web/issues/22916) |
| M17 | Open a file with a chosen app | Element +2: [meta#2948](https://github.com/element-hq/element-meta/issues/2948) |
| M19 | Keep a rolling local copy of chats and files | Element +2: [web#22731](https://github.com/element-hq/element-web/issues/22731) |
| M19 | Export one thread, or one self-contained page | Element +1: [web#31994](https://github.com/element-hq/element-web/issues/31994), [web#27074](https://github.com/element-hq/element-web/issues/27074) |
| M20 | Date label stays visible while scrolling | Element +24: [web#7575](https://github.com/element-hq/element-web/issues/7575), [x-android#2270](https://github.com/element-hq/element-x-android/issues/2270), [x-ios#1522](https://github.com/element-hq/element-x-ios/issues/1522) |
| M20 | Link straight to a date | Element +6: [web#24914](https://github.com/element-hq/element-web/issues/24914) |
| R1 | Hand over admin before the last admin leaves | Element +2: [meta#2925](https://github.com/element-hq/element-meta/issues/2925), [web#5797](https://github.com/element-hq/element-web/issues/5797) |
| R1 | Show who is invited but has not joined | Element +0: [x-ios#2090](https://github.com/element-hq/element-x-ios/issues/2090) |
| R1 | Invite people or bots from a direct chat | Element +1: [x-ios#5172](https://github.com/element-hq/element-x-ios/issues/5172) |
| R1 | Escape closes the panel; overlay on narrow windows | Element +1: [web#16518](https://github.com/element-hq/element-web/issues/16518), [web#18976](https://github.com/element-hq/element-web/issues/18976) |
| R3 | Rank people by shared rooms and recent contact | Element +2: [web#16138](https://github.com/element-hq/element-web/issues/16138), [web#16706](https://github.com/element-hq/element-web/issues/16706), [meta#2612](https://github.com/element-hq/element-meta/issues/2612) |
| R3 | Mark people already in the room | Element +0: [meta#3197](https://github.com/element-hq/element-meta/issues/3197) |
| R4 | Join all rooms of a space at once | Element +9: [web#6584](https://github.com/element-hq/element-web/issues/6584) |
| R4 | Show joined state and filter to rooms not joined | Element +5: [web#19166](https://github.com/element-hq/element-web/issues/19166), [web#18945](https://github.com/element-hq/element-web/issues/18945) |
| R4 | Search inside a space and public spaces | Element +3: [x-android#2378](https://github.com/element-hq/element-x-android/issues/2378), [x-android#6566](https://github.com/element-hq/element-x-android/issues/6566) |
| R4 | Accept a pasted link or address anywhere | Element +2: [web#12470](https://github.com/element-hq/element-web/issues/12470), [x-ios#4908](https://github.com/element-hq/element-x-ios/issues/4908) |
| R4 | Invite link survives sign-up and offers the parent space | Element +2: [web#19110](https://github.com/element-hq/element-web/issues/19110), [web#22821](https://github.com/element-hq/element-web/issues/22821) |
| R5 | Mark unread from a chosen message | Element +129: [meta#347](https://github.com/element-hq/element-meta/issues/347), [meta#2465](https://github.com/element-hq/element-meta/issues/2465); [Teams](https://support.microsoft.com/office/send-and-read-messages-in-teams-b29e60ec-76af-4d97-8c3c-a4e36f2b64aa) |
| R5 | Archive rooms until a new message arrives | Element +14: [meta#1402](https://github.com/element-hq/element-meta/issues/1402), [x-android#3704](https://github.com/element-hq/element-x-android/issues/3704), [meta#3401](https://github.com/element-hq/element-meta/issues/3401) |
| R5 | Mark all rooms or a whole space read | Element +4: [meta#2453](https://github.com/element-hq/element-meta/issues/2453), [meta#2682](https://github.com/element-hq/element-meta/issues/2682), [meta#3293](https://github.com/element-hq/element-meta/issues/3293) |
| R5 | Key to mark the current room read | Element +0: [web#26898](https://github.com/element-hq/element-web/issues/26898) |
| R6 | Keep favourites and People visible across spaces | Element +45: [web#30861](https://github.com/element-hq/element-web/issues/30861) |
| R6 | Keep low-priority, muted and space rooms out of the way | Element +43: [web#19649](https://github.com/element-hq/element-web/issues/19649), [x-android#3821](https://github.com/element-hq/element-x-android/issues/3821), [x-ios#2478](https://github.com/element-hq/element-x-ios/issues/2478) |
| R6 | Order rooms by hand, in my own sections | Element +20: [meta#1558](https://github.com/element-hq/element-meta/issues/1558), [x-android#5938](https://github.com/element-hq/element-x-android/issues/5938), [web#31887](https://github.com/element-hq/element-web/issues/31887); [Teams](https://techcommunity.microsoft.com/blog/microsoftteamsblog/introducing-the-new-microsoft-teams-chat-and-channels-experience/4275674) |
| R6 | Show spaces and rooms as one tree | Element +9: [web#19140](https://github.com/element-hq/element-web/issues/19140), [web#16696](https://github.com/element-hq/element-web/issues/16696) |
| R7 | Snooze for some hours, everywhere or per room | Element +71: [meta#1223](https://github.com/element-hq/element-meta/issues/1223); [Discord](https://support.discord.com/hc/en-us/articles/215253258); [Teams](https://support.microsoft.com/en-us/article/manage-notifications-in-teams-1cc31834-5fe5-412b-8edb-43fecc78413d) |
| R7 | Ignore joins and state events; mute chosen senders | Element +35: [meta#1088](https://github.com/element-hq/element-meta/issues/1088), [meta#1412](https://github.com/element-hq/element-meta/issues/1412), [meta#256](https://github.com/element-hq/element-meta/issues/256) |
| R7 | Notify on reactions to my messages | Element +27: [x-android#4776](https://github.com/element-hq/element-x-android/issues/4776), [meta#2934](https://github.com/element-hq/element-meta/issues/2934) |
| R7 | Sound or pop-up per room | Element +26: [web#13816](https://github.com/element-hq/element-web/issues/13816), [x-android#2982](https://github.com/element-hq/element-x-android/issues/2982), [web#20083](https://github.com/element-hq/element-web/issues/20083) |
| R7 | Treat @room apart from mentions and mute it | Element +14: [meta#1631](https://github.com/element-hq/element-meta/issues/1631), [web#12769](https://github.com/element-hq/element-web/issues/12769); [Discord](https://support.discord.com/hc/nl/articles/215253148-How-do-I-stop-everyone-mentions-from-select-servers) |
| R8 | Remove all of someone's recent messages | Element +3: [web#10819](https://github.com/element-hq/element-web/issues/10819); [Discord](https://betterantispam.com/en/blog/discord-kick-vs-ban-vs-timeout) |
| R8 | Ban across a space or by a shared list | Element +5: [meta#2553](https://github.com/element-hq/element-meta/issues/2553), [web#10516](https://github.com/element-hq/element-web/issues/10516), [web#20839](https://github.com/element-hq/element-web/issues/20839) |
| R8 | Confirm before lowering my own role | Element +3: [web#25356](https://github.com/element-hq/element-web/issues/25356) |
| R9 | A requests folder for invites from strangers | [Discord](https://support.discord.com/hc/en-us/articles/7924992471191) |
| R9 | Invite screen shows who invited and shared rooms | Element +2: [web#19620](https://github.com/element-hq/element-web/issues/19620), [web#9593](https://github.com/element-hq/element-web/issues/9593), [meta#2989](https://github.com/element-hq/element-meta/issues/2989) |
| R9 | Hide messages with chosen words | Element +1: [meta#508](https://github.com/element-hq/element-meta/issues/508), [meta#2630](https://github.com/element-hq/element-meta/issues/2630) |
| R9 | Decline all invites from someone | Element +0: [meta#3026](https://github.com/element-hq/element-meta/issues/3026), [x-android#7066](https://github.com/element-hq/element-x-android/issues/7066) |
| R10 | Announcement rooms where only chosen people post | [Discord](https://support.discord.com/hc/en-us/articles/360032008192); [Teams](https://support.microsoft.com/en-gb/teams/teams-channels/change-moderator-roles-and-settings-in-a-channel-in-microsoft-teams) |
| R10 | Optional address, copied in one click | Element +14: [web#17725](https://github.com/element-hq/element-web/issues/17725), [web#21872](https://github.com/element-hq/element-web/issues/21872), [web#14025](https://github.com/element-hq/element-web/issues/14025) |
| R10 | Set who may start calls | Element +0: [x-android#7611](https://github.com/element-hq/element-x-android/issues/7611) |
| R11 | The upgraded room replaces the old one in lists | Element +5: [web#19210](https://github.com/element-hq/element-web/issues/19210), [web#19940](https://github.com/element-hq/element-web/issues/19940), [web#19209](https://github.com/element-hq/element-web/issues/19209) |
| R11 | Explain why joining the new room failed | Element +5: [x-android#5151](https://github.com/element-hq/element-x-android/issues/5151), [x-ios#4400](https://github.com/element-hq/element-x-ios/issues/4400) |
| R12 | Drag to reorder spaces and rooms | Element +16: [web#16992](https://github.com/element-hq/element-web/issues/16992); [Discord](https://releases.sh/discord) |
| R12 | Load large space trees lazily, with search | Element +8: [meta#2141](https://github.com/element-hq/element-meta/issues/2141), [x-android#5886](https://github.com/element-hq/element-x-android/issues/5886), [meta#616](https://github.com/element-hq/element-meta/issues/616) |
| R12 | Unread counts on space icons | Element +4: [web#18728](https://github.com/element-hq/element-web/issues/18728), [meta#2983](https://github.com/element-hq/element-meta/issues/2983) |
| R12 | Space owners define collapsible categories | Element +27: [web#17378](https://github.com/element-hq/element-web/issues/17378), [meta#3217](https://github.com/element-hq/element-meta/issues/3217); [Discord](https://support.discord.com/hc/en-us/articles/115001580171) |
| A1 | Alert me to a new sign-in | Element +0: [meta#2930](https://github.com/element-hq/element-meta/issues/2930), [x-ios#4333](https://github.com/element-hq/element-x-ios/issues/4333) |
| A1 | Sign out several sessions at once | Element +1: [web#12040](https://github.com/element-hq/element-web/issues/12040) |
| A1 | Session names do not reveal the hardware model | Element +1: [x-android#4786](https://github.com/element-hq/element-x-android/issues/4786) |
| A3 | Export or import keys for chosen rooms | Element +19: [meta#1287](https://github.com/element-hq/element-meta/issues/1287), [x-android#4959](https://github.com/element-hq/element-x-android/issues/4959), [x-ios#3742](https://github.com/element-hq/element-x-ios/issues/3742) |
| A3 | Check the recovery key was saved, and remind me | Element +6: [web#15416](https://github.com/element-hq/element-web/issues/15416), [x-android#4711](https://github.com/element-hq/element-x-android/issues/4711), [web#13394](https://github.com/element-hq/element-web/issues/13394) |
| A5 | Sign-in errors say what failed | Element +11: [x-android#4556](https://github.com/element-hq/element-x-android/issues/4556), [web#11295](https://github.com/element-hq/element-web/issues/11295) |
| A5 | Pick a public server at sign-up | Element +13: [meta#1587](https://github.com/element-hq/element-meta/issues/1587) |
| A5 | Remember the last server | Element +0: [x-ios#3792](https://github.com/element-hq/element-x-ios/issues/3792) |
| D1 | Separate sizes for avatars, pictures and message text | Element +2: [web#17107](https://github.com/element-hq/element-web/issues/17107), [web#17174](https://github.com/element-hq/element-web/issues/17174), [web#14937](https://github.com/element-hq/element-web/issues/14937) |
| D2 | Custom colours and accent; follow the system | Element +70: [x-android#1265](https://github.com/element-hq/element-x-android/issues/1265), [web#7316](https://github.com/element-hq/element-web/issues/7316), [web#5844](https://github.com/element-hq/element-web/issues/5844); [Discord](https://discord.com/blog/bring-your-vibe-to-discord-with-new-themes-in-nitro) |
| D2 | Colour-blind friendly and true black themes | Element +18: [web#8664](https://github.com/element-hq/element-web/issues/8664), [web#19263](https://github.com/element-hq/element-web/issues/19263), [meta#2854](https://github.com/element-hq/element-meta/issues/2854) |
| D2 | Own messages stand out; optional bubbles | Element +8: [x-android#6998](https://github.com/element-hq/element-x-android/issues/6998), [meta#3092](https://github.com/element-hq/element-meta/issues/3092), [meta#3422](https://github.com/element-hq/element-meta/issues/3422) |
| D4 | Tray icon that matches the theme | Element +39: [web#32374](https://github.com/element-hq/element-web/issues/32374) |
| D4 | Separate badges for mentions and unreads | Element +9: [web#24554](https://github.com/element-hq/element-web/issues/24554), [web#32318](https://github.com/element-hq/element-web/issues/32318), [web#32328](https://github.com/element-hq/element-web/issues/32328) |
| D5 | Show the version and a button to install an update | Element +3: [web#32411](https://github.com/element-hq/element-web/issues/32411), [meta#3292](https://github.com/element-hq/element-meta/issues/3292), [web#15570](https://github.com/element-hq/element-web/issues/15570) |
| D6 | Right-to-left text and layout | Element +9: [x-android#1256](https://github.com/element-hq/element-x-android/issues/1256) |
| D7 | Show message times and dates in local time (today UTC) | Element +5: [web#21840](https://github.com/element-hq/element-web/issues/21840), [web#19575](https://github.com/element-hq/element-web/issues/19575); [Discord](https://gist.github.com/legowerewolf/bc0c14b72e02510e74cb2da385573432) |
| D7 | Hide unknown and empty events | Element +17: [x-android#4095](https://github.com/element-hq/element-x-android/issues/4095), [x-android#5209](https://github.com/element-hq/element-x-android/issues/5209), [x-android#5551](https://github.com/element-hq/element-x-android/issues/5551) |
| D7 | Fold floods of joins, leaves and permission changes | Element +31: [meta#1339](https://github.com/element-hq/element-meta/issues/1339), [meta#332](https://github.com/element-hq/element-meta/issues/332), [web#7133](https://github.com/element-hq/element-web/issues/7133) |

## Left out, but in demand

These are on the Left out list of parity.md. They have notable votes or other apps offer them. They
stay left out unless the owner decides otherwise. Custom emoji and sticker packs led this list and
moved into the plan on 2026-12-22, as M21.

| Feature | Demand | Notes |
|---|---|---|
| Widgets, whiteboards and games inside calls | Element +80: [meta#1319](https://github.com/element-hq/element-meta/issues/1319), [meta#3099](https://github.com/element-hq/element-meta/issues/3099), [web#18929](https://github.com/element-hq/element-web/issues/18929); [Discord](https://docs.discord.com/developers/platform/activities); [Zoom](https://www.bu.edu/tech/?p=155199); [Teams](https://learn.microsoft.com/microsoftteams/manage-chat-sensitive-meetings) |  |
| Location sharing and live location | Element +27: [x-android#2434](https://github.com/element-hq/element-x-android/issues/2434), [web#20994](https://github.com/element-hq/element-web/issues/20994) |  |
| Maths (LaTeX) rendering | Element +18: [x-android#2638](https://github.com/element-hq/element-x-android/issues/2638), [web#17326](https://github.com/element-hq/element-web/issues/17326), [x-ios#3454](https://github.com/element-hq/element-x-ios/issues/3454) |  |
| Identity servers; finding people by email or phone | Element +15: [meta#559](https://github.com/element-hq/element-meta/issues/559), [x-android#4784](https://github.com/element-hq/element-x-android/issues/4784), [web#5930](https://github.com/element-hq/element-web/issues/5930) |  |
| Jitsi rooms | Element +12: [web#15984](https://github.com/element-hq/element-web/issues/15984), [web#15887](https://github.com/element-hq/element-web/issues/15887), [web#15552](https://github.com/element-hq/element-web/issues/15552) |  |
| PDF preview in the app | Element +9: [web#29091](https://github.com/element-hq/element-web/issues/29091), [meta#3364](https://github.com/element-hq/element-meta/issues/3364) |  |
| Integration managers | Element +9: [meta#792](https://github.com/element-hq/element-meta/issues/792), [web#11736](https://github.com/element-hq/element-web/issues/11736) |  |
| Chat effects such as confetti | Element +0: [x-android#3509](https://github.com/element-hq/element-x-android/issues/3509) |  |

Two well-voted requests need the homeserver and have no row, because a client cannot do them alone:
deleting a room for everyone ([88 votes](https://github.com/element-hq/element-meta/issues/466)) and
staying quiet on other devices while one is active
([element-meta#360](https://github.com/element-hq/element-meta/issues/360)).

## Demand for planned rows

The 16 rows of parity.md with the most thumbs up, counting both the issues that ask for the row
itself and those that ask for its extras. Each issue is counted once per row.

| Row | Missing in Photon | Element votes | Issues |
|---|---|---|---|
| M21 | Custom emoji and sticker packs | 343 | 4 |
| M3 | Start a thread, list a room’s threads, see unread threads everywhere | 237 | 25 |
| M8 | Animated GIFs and stickers | 216 | 9 |
| R7 | Notifications per room, account defaults, keywords | 206 | 21 |
| M1 | Formatted text, code blocks, quotes, lists, spoilers, both ways | 200 | 25 |
| M11 | Search a room or every room | 175 | 25 |
| R5 | Right-click a room: favourite, low priority, mark read or unread, leave | 164 | 12 |
| R6 | Filter by unread, people, favourites or mentions; sections and sorting | 152 | 23 |
| M9 | Vote in, create and end polls | 120 | 7 |
| D7 | Time format, and hiding joins and leaves | 120 | 23 |
| D2 | Light, high-contrast and compact looks | 117 | 26 |
| M12 | Drag and drop, several files at once, captions | 116 | 17 |
| M13 | Jump to latest | 111 | 23 |
| C9 | Choose camera and share resolution, frame rate, bitrate and codec | 99 | 8 |
| M16 | Link previews | 98 | 12 |
| C7 | Push to talk | 93 | 4 |
