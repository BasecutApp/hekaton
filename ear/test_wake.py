"""The wake word's rules, on text as the speech reader writes it. No microphone or model needed:
    python test_wake.py
"""
from wake import after_end, after_name, alone, once, dismissed, find, leads, rest, wake

WAKES = ["Hey Hekaton.", "Hey, Hekaton, open the downloads folder.", "Hey Hackathon, find the email.",
         "Hey, Heykaton, turn the volume down a little.", "Hey, Hak Athan.", "Hi Hekaton.", "Okay Hekaton, close this.",
         "So, hey Hekaton, what time is it?", "Um, hey Hekaton.", "Uh, hey Hekaton, can you help me?", "Well, hey, Hekaton.",
         "Okay, hey Hekaton, open the calculator.", "Hey, Hikitan.", "Hey, Heckoton."]
NOT = ["Hey Kate.", "Hey, Acton, how's it going?", "Hey, Akton.", "We went to a hackathon last weekend.",
       "So Hekaton.", "Hey Siri, what's the weather?", "Hey, that's a ton of work.", "Hey, how are you doing?",
       "A cotton shirt is fine.", "Hey Keaton, nice game."]
GO = ["Go away.", "Ignore me.", "Ignore me until I say hey Hekaton again.", "Go away for now.", "Okay, go away.",
      "Hekaton, go away.", "Hykaton, go away.", "Thanks. Ignore me for a bit.", "Go to sleep.", "Stop listening.",
      "Go away. Function makes sense.", "Hey Hekaton. Go away for now."]
STAY = ["Go to the downloads folder.", "Go away from this page and open mail.", "That's all the files, now zip them.",
        "Sleep timer for thirty minutes.", "Open sleep settings.", "Make the window go away.", "Make it go away.",
        "Ignore my last message.", "Put the computer to sleep at midnight.", "Show me the go away button."]


def main():
    bad = [t for t in WAKES if not wake(t)[0]] + [t for t in NOT if wake(t)[0]]
    bad += [t for t in GO if not dismissed(t)] + [t for t in STAY if dismissed(t)]
    assert wake("So, hey Hekaton, what time is it?")[1] == "what time is it?"
    assert rest("Hey Hekaton, open mail.") == "open mail." and rest("open mail") == "open mail"
    assert find("they said so. Hey, Hekaton, open mail.") == (True, "open mail.")
    assert not find("we went to a hackathon")[0]
    assert after_name("Hekaton, open the downloads folder.") == "open the downloads folder."
    assert after_name("the show. Hey, Hikitan, what time is it?") == "what time is it?"
    assert after_name("Open the downloads folder.") is None
    assert after_end("Take your katon.", 3) == ""
    assert once("Stop. Stop. Stop. Stop.") == "Stop." and once("Hey Hekaton. Open it. Open it.") == "Hey Hekaton. Open it."
    assert once("Go on. Go on, please.") == "Go on. Go on, please." and once("") == ""
    assert alone("Hekaton.") and alone("Hack a thon!") and not alone("Hekaton, open mail") and not alone("Acton.")
    assert after_end("Hey, Hikita, open the downloads folder.", 3) == "open the downloads folder."
    assert leads("Hekaton, open mail.") == "open mail." and leads("the news. Um, Hekaton, open mail.") == "open mail."
    assert leads("I paid a lot for Hekaton.") is None and leads("Thank you.") is None
    assert not bad, bad
    print(f"all {len(WAKES) + len(NOT) + len(GO) + len(STAY)} lines right")


if __name__ == "__main__":
    main()
