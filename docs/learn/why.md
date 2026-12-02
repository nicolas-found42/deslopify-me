# Why deslopify-me

## The problem

Machine-written prose has tells. It stacks stock words such as *seamless* and *robust*. It opens with scene-setting, ends with an upbeat moral, and pads points into threes. Readers notice, and they stop trusting the text.

Fixing the tells by hand is slow. Asking a language model to "make it sound human" is fast, but the model rewrites freely: it drops a qualification, softens a number, or invents a detail. A rewrite that reads better but says something else is worse than the original.

## What deslopify-me does

deslopify-me edits the tells away and proves the meaning survived:

- It measures the text on 31 [parameters](parameters.md), each a single tell with its own floor.
- Cheap models write many small edits. A [judge](writers-and-judge.md) checks each edit, sentence by sentence, against the original.
- An edit replaces the text only when it keeps every claim, number, citation and qualification.
- The result passes only when every parameter passes on the whole document. A high average never counts.

When no edit can pass without changing the meaning, deslopify-me keeps the original and says so.

## What it does not do

deslopify-me does not check whether the source is true, and it does not decide who wrote a text. Its floors are policy choices that still need independent evidence; [calibration](calibration.md) explains how they get it.

Next: [writers and the judge](writers-and-judge.md).
