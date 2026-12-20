"""Lines for the wake test set. Positives must wake; everything else must not."""

POS_ALONE = ["Hey Hekaton.", "Hey Heckaton.", "Hey, heck a ton.", "Hey Hackathon.", "Hey, Hekaton!",
             "Hey Hekkaton?", "Hey Hecka-ton."]
POS_CMD = ["Hey Hekaton, open the downloads folder.",
           "Hey Hekaton, show me where I need to go for the printer settings.",
           "Hey Heckaton, what's on my screen right now?",
           "Hey Hackathon, find the email from yesterday.",
           "Hey Hekaton, turn the volume down a little.",
           "Hey, heck a ton, take a screenshot.",
           "Hey Hackathon, open Spotify and play something calm.",
           "Hey Hekaton, where is the dark mode setting?"]
POS_LEAD = ["Um, hey Hekaton.", "Okay, hey Hekaton, open the calculator.", "So, hey Hackathon, what time is it?",
            "Uh, hey Hekaton, can you help me with this?"]
POS_OTHER = ["Hi Hekaton.", "Okay Hekaton, close this window.", "Hello Hekaton, are you there?"]
POSITIVE = POS_ALONE + POS_CMD + POS_LEAD + POS_OTHER

# Sound-alikes and other assistants' names: none of these may wake it.
HARD = ["Hey Kate.", "Hey Kate, come here for a second.", "Hey Katie, are you ready?", "A cotton shirt is fine.",
        "It's made of a cotton blend.", "Hey, can you hear me?", "Hey Keaton, nice game.", "Hey Hector, over here.",
        "Hey Acton, how's it going?", "Hey, that's a ton of work.", "Hey, it's a ton.", "Heck of a time to call.",
        "Hey, I'm on it.", "Hey Siri, what's the weather?", "Hey Google, set a timer.", "Hey Cortana.",
        "Okay Google.", "Hey Kenton.", "Hey Peyton, nice shot.", "Hey Clayton.", "Hey, back at it again.",
        "Hey Eaton.", "Hey Hekate.", "Hey, how was Haiti?", "Hey Kathy, are you coming?", "Hey Hackett.",
        "We went to a hackathon last weekend.", "The hackathon starts at nine.", "Heck, a ton of people came.",
        "Hey, how are you doing?", "Hey there.", "Hi Ken, it's done.", "Hey, grab a carton of milk.",
        "Hey Hank, it's on.", "Hey, catch a ton of fish.", "Hey Kaitlyn.", "Hey Kaden, come on.",
        "Okay, hack it on.", "Hey, attack on the left.", "Hey, I can tell.", "Hey Dalton.", "Hey Hamilton.",
        "Hey Houston, we have a problem.", "Hey Heston.", "Hey Hayden.", "Hey, Hector's on.", "Hey Becca, done?",
        "Hey, check it out.", "Hey, Ethan.", "Hey, Megatron.", "Hey, Decathlon is open.", "Hey, hit the button."]

# "Go away" and "ignore me" (must put it to sleep) and ordinary requests (must not).
DISMISS = ["Go away.", "Ignore me.", "Ignore me until I say hey Hekaton.", "Go away for now.", "Okay, go away.",
           "Hekaton, go away.", "Ignore me for a bit.", "Go to sleep.", "Stop listening.", "All right, go away.",
           "Ignore me until I say hey Hekaton again.", "Thanks, go away."]
NOT_DISMISS = ["Go to the downloads folder.", "Ignore the first email and open the second.", "Open sleep settings.",
               "Go ahead and send it.", "Go back a page.", "Make the window go away.", "Turn off sleep mode.",
               "Put the computer to sleep at midnight.", "Ignore my last message.", "Go away from this page and open mail.",
               "Show me the go away button.", "What's that all about?", "Stop the music.", "Leave the file where it is.",
               "Go up one folder.", "Set a timer for ten minutes.", "That's all the files, now zip them.",
               "Sleep timer for thirty minutes.", "Open the settings for sleep and power."]

# Everyday talk; many lines open with a greeting, where a misread name would wake it.
CHAT = [
    "Hey, did you see the game last night?", "Hey, can you grab me a coffee?", "Hey, what time is the meeting?",
    "Hi, I'm calling about my order.", "Okay, so here's the plan for tomorrow.", "Oh, I forgot to tell you something.",
    "Hey, how's your mom doing?", "Hello, is anyone there?", "Hey, check this out.", "Okay, let's get started.",
    "Hey, are you coming to dinner?", "Hi everyone, welcome back to the show.", "Oh no, I left my keys in the car.",
    "Hey, I'll be there in ten minutes.", "Okay, that makes sense.", "Hey, nice to meet you.", "Hi there, how can I help?",
    "Hey, do you have a second?", "Okay, I think we're done here.", "Oh, that's a great idea.", "Hey, look at this.",
    "Hey, did you finish the report?", "Hi, my name is Sam and I'll be your server.", "Okay, so what happened next?",
    "Hey, can I borrow your charger?", "Oh wow, that's a lot of snow.", "Hey, turn that up, I love this song.",
    "Hello and welcome to today's episode.", "Hey, it's me again.", "Okay, one more time from the top.",
    "Hey, what are you working on?", "Hi, I think I have the wrong number.", "Oh, I see what you mean.",
    "Hey, the package came today.", "Okay, now press the red button.", "Hey, where did you park?",
    "Hey, can we talk later?", "Yo, what's up?", "Hey, happy birthday!", "Okay, let me think about it.",
    "Hey, the kids are home.", "Hi, I'd like a table for two.", "Oh, that's not good.", "Hey, did it work?",
    "Okay, everybody, listen up.", "Hey, careful with that.", "Hello, this is a reminder about your appointment.",
    "Hey, you dropped something.", "Okay, so the trick is to go slow.", "Hey, are we still on for Friday?",
    "I went to the store and they were out of milk.", "The traffic was terrible this morning.",
    "We should paint the fence before winter.", "My brother is moving to a new apartment next month.",
    "I think the printer is out of paper again.", "Can you believe how cold it got last night?",
    "The dog keeps barking at the mailman.", "I need to call the bank about my card.",
    "Let's order pizza tonight, I'm too tired to cook.", "The new update broke the sound on my laptop.",
    "She said the train was running late.", "We won the game in overtime.", "I can't find the remote anywhere.",
    "The meeting got moved to three o'clock.", "I'll send you the file after lunch.", "That movie was way too long.",
    "My phone battery dies so fast now.", "We need more coffee filters.", "The garden looks great this year.",
    "I'm going to the gym after work.", "Did anyone take out the trash?", "The kids have a field trip on Monday.",
    "I fixed the leak under the sink.", "It's supposed to rain all weekend.", "I started reading a new book.",
    "The internet has been slow all day.", "We're out of eggs and bread.", "He finally got the job.",
    "I forgot my password again.", "Let's take the long way home.", "That restaurant closed last year.",
    "The concert was amazing.", "I have a dentist appointment tomorrow.", "Turn left at the next light.",
    "That's a ton of laundry.", "It took a ton of work to finish.", "Heck, I don't even know.", "What the heck was that?",
    "We went to a hackathon in the fall.", "Kate is coming over later.", "This cotton shirt shrank in the wash.",
    "The kettle is on.", "Keaton scored twice.", "Ask Hector about the car.", "Clayton fixed the fence.",
]

GAME = ["Enemy spotted!", "Reloading!", "Hey, over here!", "Objective captured.", "I need healing!", "Push middle!",
        "Hey, back up!", "Nice shot!", "Okay, let's go!", "Hey, take the left side!", "Hey, can I get a heal?",
        "Watch out, sniper!", "They're rotating to B.", "Hey, help me out here!", "Fall back!", "Grenade!",
        "Hey, nice one!", "Defend the point!", "Hey, check your six!", "Incoming!", "Round two, fight!", "Victory!",
        "Defeat.", "Hey, I'm going in!", "Cover me!", "Ultimate ready!", "Hey Hector, watch the flank!",
        "Hey Keaton, behind you!", "Attack on the left!", "Hey, a ton of them are coming!", "Stop!", "Stop, stop!"]

# One side of a conversation with someone in the room: short replies, no name in them. The first three
# opened Talk on a real evening: the small reader wrote a lone "Hekaton." over each.
REPLIES = [
    "I have no idea what you're talking about.", "How are you doing?", "Thank you.", "Thanks.", "Yeah.",
    "Yeah, I know.", "No, not really.", "What?", "Okay.", "Okay, cool.", "Sure.", "I don't know.",
    "I don't think so.", "Are you serious?", "Really?", "That's funny.", "Oh, nice.", "Right.", "Exactly.",
    "Hold on.", "Wait, what?", "One second.", "I'll be right there.", "Hang on a minute.", "What did you say?",
    "Can you say that again?", "I'm good, how are you?", "Not bad.", "Pretty good.", "Me too.", "Same here.",
    "No way.", "That's crazy.", "I know, right?", "Sounds good.", "Let me check.", "I'm not sure.",
    "Maybe later.", "Sorry, what?", "Sorry about that.", "No problem.", "You're welcome.", "Good night.",
    "See you tomorrow.", "Talk to you later.", "Love you.", "Bye.", "Uh huh.", "Mm hmm.", "Hmm.", "Oh my god.",
    "Come on.", "Let's go.", "Who is this?", "What happened?", "Where are you?", "When did that happen?",
    "Why would they do that?", "I told you already.", "I was just thinking about that.", "It's fine.",
    "Don't worry about it.", "That makes sense.", "I like it.", "Get that.", "Okay, I'll do it.",
    "I can't hear you.", "You're breaking up.", "Is it working now?", "I'm on the phone.", "Give me a minute.",
    "What are you doing?", "How was your day?", "I'm so tired.", "It was okay.", "Good for you.",
    "Nice, congrats.", "Are you hungry?", "What do you want to eat?", "I already ate.", "It's in the kitchen.",
    "Did you call him?", "She said no.", "He's not here.", "We'll see.", "I guess so.", "That's what I said.",
    "You know what I mean?", "Honestly, I don't care.", "Actually, never mind.",
]
