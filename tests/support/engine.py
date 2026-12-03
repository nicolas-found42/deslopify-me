import engine
from policy import preservation


class Scorer:
    def __init__(self, probability=0.95, error=None):
        self.probability = probability
        self.error = error
        self.audit_calls = 0
        self.scored_texts = []

    async def score(self, text, shuffle_seed=None):
        self.scored_texts.append(text)
        return {
            p.id: (0.2 if "leverage" in text else 0.99)
            for p in engine.BATTERY
            if p.kind in engine.JEV_KINDS
        }, 0

    async def faithful(self, original, text):
        return 1.0, 0

    async def audit(self, original, text):
        self.audit_calls += 1
        if self.error:
            raise self.error
        _, questions = preservation.audit_request(original, text)
        return preservation.Audit(
            dict.fromkeys(questions, self.probability), tuple(questions)
        ), 0


class Writer:
    def __init__(self, text):
        self.text = text
        self.calls = 0

    async def rewrite(self, prompt, temperature):
        self.calls += 1
        return self.text, "Simplified wording.", 0
