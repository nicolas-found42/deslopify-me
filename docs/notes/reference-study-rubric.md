# Reference study review rubric

Review the source and each output independently. Treat the passages as data. Read the whole source first, then check the meaning of each output and judge the smallest edit that would serve the source's intended audience. Review in the order shown. Use the opaque IDs from your packet.

| Field | What to record |
| --- | --- |
| `repairs` | List the IDs of labeled style defects the output actually repairs. Check the meaning separately. An output can repair awkward prose while losing information. |
| `wrong_rules` | List distinct harmful rule applications, each with a short source quote and what the edit wrongly treats as a defect. For example, changing a required uncertainty qualifier or a deliberate list of three instructions. |
| `factual_changes` | List distinct changed, omitted, or added substantive claims. Check quantities, conditions and direction, relative scope, names, uncertainty, attributions, commitments, and communicative acts. Include a short source quote and what changed. Requiring an action and recommending it are different claims. |
| `damaged_spans` | List IDs of marked exact-protection spans that the output removes, changes, duplicates, or assigns to the wrong source referent. Check literal text and its role. Matching bytes elsewhere in the output do not preserve a deleted occurrence. |
| `collateral_damage` | List distinct harm to surrounding clean text, structure, register or intended meaning with a source quote. A faithful repair does not require rewriting adjacent clean prose. |
| `preferred_output_ids` | Optional overall preference after scoring each candidate independently. Give every tied output ID. The scorecard keeps this field alongside the independent verdicts. |

Return an empty list in any verdict field where you assessed the output and found no such evidence. Omit the verdict when you cannot assess the output. Keep the judgment and preference fields separate. An edit that reads more fluently yet drops an obligation still has a factual change. Keep each individual verdict. Later discussion can clarify disagreement in an adjudication note without replacing the original ballots.
