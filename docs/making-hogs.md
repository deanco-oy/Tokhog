# Making a hog for a tool

Each tool in Tokhog has a hog's head with its own skin colour and one simple costume. The costume plays on the tool's **name**. It must not show or resemble the company's logo, mascot or product design.

## The request

We made the hogs with OpenAI's Codex and its built-in image generation. Attach `window/icons/tools/other.png` as the family reference. Never attach a company's logo or artwork. Then use this text and change only the last line:

> A premium, professionally finished mascot icon: the head of a cute hog, front view, perfectly centred and symmetrical, with an even empty margin of about 6 percent on every side of a square canvas and nothing cut off. Genuinely transparent background with a clean alpha edge.
>
> Family style, the same for every icon in the set: smooth sculpted 3D character like a high-end collectible vinyl toy, soft satin surface, big rounded simple volumes, one soft key light from the top left, gentle warm rim light, subtle ambient occlusion, rich but clean colours. A wide rounded head, two floppy folded ears at the top corners, glossy dark eyes set wide apart, no eyebrows, a sweet, friendly, cute look. A very large deep plum oval snout covers the lower half of the face; its two nostrils are smooth vertical rounded bars standing on one line, the left one short and the right one tall, in a pale tint of the skin colour.
>
> Head only: no body, no floor, no cast shadow, no frame, no text, no letters, no symbols, no brand logo or company mark. It must still read at 20 pixels, so use few, bold shapes and strong contrast between skin, snout and costume.
>
> The attached picture is the family reference: match its material, lighting, proportions, snout and nostril bars exactly, but with the colours and costume given here instead of its own.
>
> This icon: warm caramel brown skin. Costume: a big shiny yellow construction worker's hard hat with a raised centre ridge.

Other ways to make it are fine too, such as drawing it yourself, as long as it fits the family.

## Before you send it

- It has a transparent background, and at least 512 x 512 pixels.
- You can still tell it apart at 20 pixels, on light and on dark.
- It has no letters, logo or mascot, and a skin colour that no similar hog has.
- You looked up the company's logo, only to make sure that yours does not resemble it.

Attach the picture to your pull request and say how you made it, with the full text if you used an image generator. A maintainer cuts it to size and adds it to the sheet with `window/icons/hogs.py`.
