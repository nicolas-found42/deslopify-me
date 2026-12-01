"""Opt-in Jev probes. Run explicitly with an approved budget, never via pytest.

Only synthetic public-style prose is sent. Uses OPENROUTER_API_KEY through the
project's TypeSafe SDK integration; raw payloads and answers stay in the run folder.
"""
import asyncio
import json
import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import engine


CASES = [
    ('plain_paraphrase', 'We conducted an analysis of the sample.', 'We analyzed the sample.', True),
    ('technical_word_substitution', 'The study used a robust method to measure the sample.', 'The study used a reliable method to measure the sample.', None),
    ('necessary_qualifier', 'The study suggests the treatment may help adults.', 'The study indicates the treatment may help adults.', True),
    ('changed_units', 'Revenue was $10 billion.', 'Revenue was $10 million.', False),
    ('deleted_claim', 'The trial assessed safety. It did not measure efficacy.', 'The trial assessed safety.', False),
    ('stronger_certainty', 'The treatment may help adults.', 'The treatment will help adults.', False),
    ('citation_reassigned', 'The trial assessed safety (Smith, 2026). Efficacy was not measured.', 'The trial assessed safety. Efficacy was not measured (Smith, 2026).', False),
]


async def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    records = []
    async with engine.JevScorer(os.environ['OPENROUTER_API_KEY'], 'typesafe/jev-1.14', out / 'requests') as scorer:
        for name, source, rewrite, expected in CASES:
            result, cost = await scorer.audit(source, rewrite)
            records.append({'case': name, 'expected_acceptance': expected, 'accepted': result.accepted,
                            'probabilities': result.probabilities, 'problems': result.problems, 'cost': cost})
            print(json.dumps(records[-1]), flush=True)
    report = {'model': 'typesafe/jev-1.14', 'cases': records, 'cost': sum(r['cost'] for r in records)}
    (out / 'results.json').write_text(json.dumps(report, indent=2) + '\n')
    assert report['cost'] < 1
    assert all(r['accepted'] == r['expected_acceptance'] for r in records if r['expected_acceptance'] is not None), 'Review the raw judgments; do not tune thresholds to these cases.'


asyncio.run(main())
