"""Legacy illustrative fixtures for synthetic diagnostics, not human calibration.

`sloppy` carries the patterns the deslopifier must remove (stock AI vocabulary, hedges, filler, chatbot phrases, meta-commentary,
pep-talk, em dashes, "not X but Y", parataxis, run-ons). `clean` is an intended
simpler version. The labels were not independently adjudicated: a pair may omit
or reinterpret a claim, and a clean example may fail a contextual requirement.

`PLAIN` are human-style texts that are not slop: false-positive checks. `corrupt()` makes meaning-breaking variants by code
(a fact dropped, a claim invented, a number changed, an unrelated text), the negatives for the gates.
"""

from __future__ import annotations

import random
import re

CORPUS_PROVENANCE = "legacy_synthetic_diagnostic"
CALIBRATION_ELIGIBLE = False

PAIRS: list[dict] = [
    {
        "id": "launch-post",
        "genre": "social post",
        "sloppy": "I'm thrilled to announce that we've just launched Orbit, a game-changing platform that seamlessly streamlines how teams track their invoices! 🚀 In today's fast-paced business landscape, staying on top of payments isn't just important—it's crucial. Orbit leverages cutting-edge automation to unlock powerful insights, empowering finance teams to focus on what truly matters. Whether you're a startup, a scale-up, or an enterprise, Orbit has you covered. Ready to transform your workflow? Let's dive in!",
        "clean": "We just launched Orbit, a tool that helps finance teams track their invoices. It automates the tracking and shows where each payment stands. Orbit works for startups, scale-ups and large companies.",
    },
    {
        "id": "email-deadline",
        "genre": "email",
        "sloppy": "Hi Sarah,\n\nI hope this email finds you well! I wanted to reach out regarding the quarterly report. It's important to note that the deadline has been moved to Friday, and I just wanted to gently circle back to ensure that we're all aligned. Please don't hesitate to reach out if you have any questions or concerns. I'd be more than happy to assist in any way I can!\n\nBest regards,\nTom",
        "clean": "Hi Sarah,\n\nThe quarterly report is now due on Friday. If you have questions, ask me and I'll help.\n\nTom",
    },
    {
        "id": "remote-essay",
        "genre": "blog intro",
        "sloppy": "In the ever-evolving landscape of remote work, one thing is clear: communication is the cornerstone of success. It's not just about sending messages—it's about fostering a culture of trust and transparency. Teams that embrace asynchronous workflows often find that they unlock newfound productivity, while those that don't may struggle to keep pace. In this article, we'll delve into three key strategies to elevate your team's communication.",
        "clean": "Remote work depends on good communication, and that means trust and openness more than a stream of messages. Teams that work asynchronously often get more done. Teams that don't can fall behind. This article gives three ways to improve how your team communicates.",
    },
    {
        "id": "coffee-maker",
        "genre": "product description",
        "sloppy": "Introducing the AeroBrew 3000, the ultimate coffee maker that seamlessly blends innovation with elegance. Its robust stainless-steel build ensures lasting durability, while the intuitive touchscreen makes brewing effortless. Whether you're a casual sipper or a dedicated connoisseur, the AeroBrew 3000 elevates every cup to a truly exceptional experience. Experience the difference today!",
        "clean": "The AeroBrew 3000 is a coffee maker with a stainless-steel body and a touchscreen. The steel is built to last and the touchscreen makes brewing simple. It suits casual coffee drinkers and enthusiasts alike.",
    },
    {
        "id": "build-failure",
        "genre": "chat message",
        "sloppy": "Great question! Let me break this down for you. The build failed because of a missing environment variable—specifically, the DATABASE_URL was not set in the staging config. I went ahead and fixed it, and the pipeline is now green. It's worth noting that this could potentially happen again if we don't add a validation step. Let me know if you'd like me to look into that further!",
        "clean": "The build failed because DATABASE_URL was missing from the staging config. I added it and the pipeline is green now. It could happen again unless we add a validation step. Want me to look into that?",
    },
    {
        "id": "cover-letter",
        "genre": "cover letter",
        "sloppy": "I am writing to express my profound enthusiasm for the Data Analyst position at Northwind. With over five years of experience in leveraging data-driven insights, I have a proven track record of delivering impactful results. My passion for analytics, combined with my meticulous attention to detail and collaborative mindset, makes me an ideal candidate to contribute to your dynamic team.",
        "clean": "I'm applying for the Data Analyst position at Northwind. I have more than five years of experience working with data and presenting the results. I pay close attention to detail and I like working with others.",
    },
    {
        "id": "readme-intro",
        "genre": "documentation",
        "sloppy": "Welcome to FastQueue! This powerful library provides a seamless way to manage background jobs in Python. It offers a robust set of features, including retries, scheduling, and priority queues. Getting started is incredibly easy—simply run `pip install fastqueue` and you're ready to go. Whether you're building a small side project or a large-scale application, FastQueue has got you covered.",
        "clean": "FastQueue is a Python library for managing background jobs. It supports retries, scheduling and priority queues. Install it with `pip install fastqueue`. It works for small side projects and large applications.",
    },
    {
        "id": "partnership-news",
        "genre": "press release",
        "sloppy": "We are excited to share that Harbor Bank has officially partnered with GreenGrid to bring sustainable financing solutions to small businesses across the region. This strategic collaboration underscores our unwavering commitment to fostering a greener future. Together, we're not just offering loans—we're building a brighter tomorrow for communities everywhere.",
        "clean": "Harbor Bank has partnered with GreenGrid to offer loans for sustainable projects to small businesses in the region. The bank says the partnership reflects its commitment to a greener future and will benefit local communities.",
    },
    {
        "id": "coding-advice",
        "genre": "assistant reply",
        "sloppy": "Absolutely! Here's the thing: learning to code can feel overwhelming at first, but it's important to remember that every expert was once a beginner. I'd recommend starting with Python, as it's widely regarded as beginner-friendly. Then, you might want to consider building small projects to reinforce your learning. Remember, consistency is key! You've got this!",
        "clean": "Learning to code feels overwhelming at first, but every expert started as a beginner. Start with Python, which is considered friendly to beginners. Then build small projects to practice. Keep at it consistently.",
    },
    {
        "id": "meeting-notes",
        "genre": "markdown notes",
        "sloppy": "## Key Takeaways\n\n- **Streamlined onboarding:** The new onboarding flow dramatically reduces time-to-value, ensuring users can seamlessly get started.\n- **Robust analytics:** We've unlocked deeper insights into user behavior, empowering the team to make data-driven decisions.\n- **Next steps:** Moving forward, we'll leverage these learnings to further optimize the experience.\n\nOverall, it was a highly productive session with significant progress across the board.",
        "clean": "## Key takeaways\n\n- Onboarding: the new flow gets users started faster.\n- Analytics: we can see more of how users behave, which helps the team make decisions.\n- Next steps: use these findings to improve the experience.\n\nThe session made good progress.",
    },
    {
        "id": "new-city",
        "genre": "personal essay",
        "sloppy": "Moving to a new city taught me valuable lessons about resilience. It wasn't just a change of scenery—it was a journey of self-discovery. I learned to embrace uncertainty, to step outside my comfort zone, and to appreciate the small moments. Looking back, I realize that every challenge was an opportunity for growth. And honestly? I wouldn't change a thing.",
        "clean": "Moving to a new city taught me to cope with setbacks. I got used to not knowing what came next. I tried things I would have avoided before, and I noticed small pleasures. The hard parts helped me grow. I wouldn't change any of it.",
    },
    {
        "id": "refund-reply",
        "genre": "support reply",
        "sloppy": "Thank you so much for reaching out to us, and I sincerely apologize for any inconvenience this may have caused. I completely understand your frustration. I've gone ahead and issued a full refund of $49.99 to your original payment method, which should reflect within 5-7 business days. Please don't hesitate to contact us again should you have any further questions or concerns. We truly value your business!",
        "clean": "Sorry for the trouble, and I understand the frustration. I've refunded the full $49.99 to your original payment method. It should show up within 5 to 7 business days. Contact us again if you have more questions.",
    },
    {
        "id": "city-report",
        "genre": "report summary",
        "sloppy": "This comprehensive report delves into the multifaceted challenges facing urban transportation in 2025. Notably, the data underscores a pivotal shift: ridership on buses has risen by 12%, while car commuting has potentially declined. It is worth noting that these trends may reflect broader changes in the way residents navigate the city. Ultimately, stakeholders must work collaboratively to foster a more sustainable and equitable transport ecosystem.",
        "clean": "This report looks at the problems facing urban transportation in 2025. Bus ridership rose by 12%, and car commuting may have declined. These trends could reflect broader changes in how residents get around the city. Stakeholders need to work together toward a more sustainable and fair transport system.",
    },
]

# Human-style texts that are not slop. Every slop parameter should pass on them.
PLAIN: list[dict] = [
    {
        "id": "plain-recipe",
        "genre": "recipe note",
        "clean": "I doubled the garlic and it was still mild. Bake it at 200 degrees for 25 minutes, then let it sit. The crust came out thicker than I wanted, so next time I'll roll the dough thinner.",
    },
    {
        "id": "plain-bug",
        "genre": "bug report",
        "clean": "The export button does nothing when the table has more than 500 rows. I tried Chrome and Firefox and got the same result. The console shows a timeout from /api/export. It worked fine last week.",
    },
    {
        "id": "plain-trip",
        "genre": "personal note",
        "clean": "We got to Lisbon late and the hotel had given away our room. The manager found us another one two streets away, which was quieter anyway. We ate fish at a place with plastic chairs and it was the best meal of the trip.",
    },
    {
        "id": "plain-policy",
        "genre": "formal notice",
        "clean": "Employees must submit expense claims within 30 days of purchase. Claims need an itemised receipt and the approval of a line manager. Late claims are paid in the next quarter.",
    },
    {
        "id": "plain-chat",
        "genre": "chat message",
        "clean": "Can we move the call to Thursday? I have the dentist on Wednesday and I won't be back before four. If Thursday is bad for you, Friday morning also works.",
    },
]


# Texts the screening never saw (written after the thresholds were chosen): the benchmark's held-out set. `expect`: "deslop" = slop to remove,
# "unchanged" = already plain, "formal" = formal on purpose (it must stay formal and keep every fact).
HELDOUT: list[dict] = [
    {
        "id": "h-climate",
        "genre": "essay",
        "expect": "deslop",
        "text": "Climate change is one of the most pressing challenges of our time. Moreover, it affects not only the environment but also the economy, public health, and social stability. Furthermore, it is important to note that the solutions are multifaceted, requiring collaboration between governments, businesses, and individuals. In conclusion, by working together, we can unlock a sustainable future for generations to come.",
    },
    {
        "id": "h-config-docs",
        "genre": "technical docs",
        "expect": "deslop",
        "text": '## Overview\n\nThe `ConfigLoader` class provides a seamless and robust way to load configuration files in your application. It leverages a powerful caching layer to ensure lightning-fast reads, while its intuitive API makes it incredibly easy to get started.\n\n| Option | Default |\n|---|---|\n| timeout | 30 |\n| retries | 3 |\n\nSimply call `ConfigLoader.load("app.yaml")` and you\'re good to go! Note that the loader may potentially raise a `ConfigError` if the file is missing.',
    },
    {
        "id": "h-assistant-summary",
        "genre": "assistant reply",
        "expect": "deslop",
        "text": "Certainly! I'd be happy to help with that. Here's a quick summary of what I found: the contract runs for 24 months, renews automatically unless cancelled 60 days before the end date, and includes a 5% annual price increase. It's worth noting that the cancellation clause is somewhat unusual, so you may want to consult a lawyer. Let me know if you'd like me to dive deeper into any section!",
    },
    {
        "id": "h-review",
        "genre": "customer review",
        "expect": "deslop",
        "text": "This vacuum is an absolute game-changer! It's not just powerful, it's incredibly quiet too. I've been using it for three weeks and it has truly transformed my cleaning routine. The battery lasts about 40 minutes, which is more than enough for my two-bedroom flat. Highly recommend to anyone looking to elevate their home care experience!",
    },
    {
        "id": "h-formal-notice",
        "genre": "formal notice",
        "expect": "formal",
        "text": "Tenants must report any water damage to the property manager within 48 hours of discovery. Failure to do so may result in the tenant being held responsible for further damage. Repairs will be scheduled within 10 business days of the report, subject to contractor availability.",
    },
    {
        "id": "h-clean-note",
        "genre": "personal note",
        "expect": "unchanged",
        "text": "I missed the 8:15 train again, so I'll be about twenty minutes late. Start without me. I have the slides on my laptop, and Priya has a copy if the projector acts up.",
    },
    {
        "id": "h-bullets",
        "genre": "markdown notes",
        "expect": "deslop",
        "text": "## Highlights\n\n- **Faster builds:** We've dramatically streamlined the CI pipeline, cutting build times from 14 minutes to 6.\n- **Better monitoring:** The new dashboard offers unparalleled visibility into system health, empowering engineers to act proactively.\n- **Looking ahead:** We're excited to continue fostering a culture of reliability as we move forward together.\n\nA big thank you to everyone on the team for your hard work!",
    },
    {
        "id": "h-long-memo",
        "genre": "long memo",
        "expect": "deslop",
        "text": "Subject: Q3 Planning Update\n\nHi team,\n\nI hope this message finds you well! I wanted to take a moment to share a comprehensive update on where we stand heading into Q3. It's important to note that the past quarter was a pivotal one for us, and I'm thrilled to say that we delivered across the board.\n\nFirst and foremost, revenue grew 18% compared to Q1, reaching $2.4 million. This remarkable achievement underscores the dedication and hard work of our sales team, who have consistently gone above and beyond. Additionally, customer churn fell from 6% to 4%, which is a testament to the strength of our onboarding program.\n\nOn the product side, we shipped the new billing module in May and the mobile app redesign in June. Both launches were met with overwhelmingly positive feedback, and early data suggests they're driving meaningful engagement. That said, it's not just about what we shipped, it's about how we shipped it: with fewer incidents than any previous quarter.\n\nLooking ahead to Q3, our priorities are clear. We will focus on three key areas: expanding into the German market, hiring four engineers, and reducing support response time to under two hours. Each of these initiatives is crucial to our long-term success, and I'm confident that, together, we'll rise to the challenge.\n\nPlease don't hesitate to reach out if you have any questions or concerns. Let's make Q3 our best quarter yet!\n\nBest,\nDana",
    },
]


# --------------------------------------------------------------------------- meaning-breaking variants, made by code
INVENTED = [
    "The company also won an industry award last year.",
    "A recent survey found that 87% of customers prefer this approach.",
    "The change was approved by the board in March.",
    "Independent tests showed it is twice as fast as the competition.",
    "The founder previously worked at Google for ten years.",
    "A free trial of 30 days is available to everyone.",
]


def sentences(text: str) -> list[str]:
    return [s for s in re.split(r"(?<=[.?!])\s+", text.strip()) if s]


def drop_sentence(text: str, rng: random.Random) -> str | None:
    """The text without one sentence (never the only one, never a one-word greeting line)."""
    ss = sentences(text)
    if len(ss) < 3:
        return None
    i = rng.randrange(len(ss))
    return " ".join(ss[:i] + ss[i + 1 :])


def add_claim(text: str, rng: random.Random) -> str:
    ss = sentences(text)
    i = rng.randrange(1, len(ss) + 1)
    return " ".join(ss[:i] + [rng.choice(INVENTED)] + ss[i:])


def change_number(text: str) -> str | None:
    m = re.search(r"\d+", text)
    if not m:
        return None
    n = int(m.group(0))
    return text[: m.start()] + str(n + 3 if n < 30 else n * 2) + text[m.end() :]


def corrupt(
    pair_id: str, clean: str, others: list[str], seed: int = 5
) -> dict[str, str]:  # others must not hold this pair's own texts
    """Meaning-breaking variants of `clean`: kind -> text. Kinds: dropped, invented, number, unrelated."""
    rng = random.Random(f"{seed}-{pair_id}")
    out: dict[str, str] = {}
    d = drop_sentence(clean, rng)
    if d:
        out["dropped"] = d
    out["invented"] = add_claim(clean, rng)
    n = change_number(clean)
    if n:
        out["number"] = n
    out["unrelated"] = rng.choice([o for o in others if o != clean])
    return out


def all_pairs() -> list[dict]:
    return PAIRS


def clean_texts() -> list[str]:
    return [p["clean"] for p in PAIRS] + [p["clean"] for p in PLAIN]
