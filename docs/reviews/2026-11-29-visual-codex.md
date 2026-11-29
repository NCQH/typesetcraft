**Visual is promising, but I would keep it experimental for V5. Score: 6/10.** The formatting and toolbar integration are credible; hidden selection, permissive folding, and stale asset caches still undermine editing confidence.

This is a static review of the files and three screenshots. I read files directly, changed nothing, and ran no commands or tests. The reproductions below are derived from code, rather than executed failures.

**Correctness findings**, ordered roughly by impact. Paths below are relative to the repository root.

1. **[high] Folds swallow surrounding content on the same source line.**  
   `crates/ui-egui/src/visual.rs:670–712` extracts a formula, table, or graphic but folds its **entire line range**. The replacement does not preserve text outside that construct.

   Failing inputs:

   ```latex
   Before \begin{equation}x=1\end{equation} After
   ```

   ```latex
   \includegraphics{plot}\caption{Measured result}
   ```

   With the caret elsewhere, the first loses “Before” and “After”; the second loses the caption. Similarly, `\begin{document}Hello` hides “Hello” in the preamble (`:648–650`). Fold only standalone constructs, or preserve source spans before and after them.

2. **[high] Selection across a closed block has no reliable visible representation.**  
   `crates/ui-egui/src/line_editor.rs:1112–1152`, `:1222–1236`; `crates/ui-egui/src/visual.rs:741–764`.

   Reproduction:

   ```latex
   Before
   \begin{equation}
   x=1
   \end{equation}
   After
   ```

   Select from “Before” through “After,” leaving the active endpoint outside the equation. Hidden lines are skipped; the fold maps every displayed character to byte zero; selection is painted against the fallback text galley; then the centered picture is painted independently. The preamble’s opaque bar also covers its selection highlight.

   The source selection can include content without clearly showing that inclusion. Paint a selection state over the complete block rectangle, including partial-selection treatment, and consider opening folds intersected by selection.

3. **[high] The scanner interprets literal examples as document structure.**  
   `crates/ui-egui/src/visual.rs:516–532`, `:648–718`.

   There is no verbatim-environment state or `\verb` handling. For example:

   ```latex
   \begin{verbatim}
   \begin{equation}
   x=1
   \end{equation}
   \end{verbatim}
   ```

   The literal equation becomes a fold and may be submitted for rendering in a trusted project. Likewise, `\verb|\begin{document}|` can establish a false body boundary. Substring searching also accepts escaped command-looking text.

   Add lexical handling for escapes, comments, inline verbatim, and verbatim environments before recognizing structural commands.

4. **[high] Nested environments can fold through the wrong closing delimiter.**  
   `crates/ui-egui/src/visual.rs:663–706`.

   Closing searches find the first matching marker without nesting depth. This valid nested-table case closes the outer fold at the inner table:

   ```latex
   \begin{tabular}{c}
   \begin{tabular}{c}
   inner
   \end{tabular}
   \end{tabular}
   ```

   The outer closing line is left outside the fold. An unclosed environment can similarly consume a later block’s closing marker. Track an environment stack; when structure is ambiguous, retain source.

5. **[high] Formula pictures do not invalidate when macros or the toolchain change.**  
   `crates/ui-egui/src/visual_assets.rs:24–28`, `:72–76`, `:120–127`; `crates/ui-egui/src/editor.rs:784–797`.

   Reproduction:

   ```latex
   \newcommand{\R}{\mathbb{R}}
   ...
   \begin{equation}
   \R
   \end{equation}
   ```

   Render it, then redefine `\R` as `\mathbb{C}`. The cache key remains the formula string, so the old picture survives. A failed formula also remains failed after fixing its macro or installing the missing engine.

   Include a macro/toolchain revision in the key and retry failures when their dependencies change.

6. **[medium] Figure edits and repaired failures remain stale indefinitely.**  
   `crates/ui-egui/src/visual_assets.rs:55–56`, `:72–76`, `:95–104`.

   Render `\includegraphics{plot.png}`, then replace `plot.png`. Alternatively, request a missing figure and create it afterward. The path stays in `known`, so neither case reloads until the asset store resets.

   Track file revisions and invalidate both successful and failed results. Preserve errors for display instead of silently discarding them.

7. **[high] The figure-size guard does not bound raster memory.**  
   `crates/ui-egui/src/visual_assets.rs:161–173`; `crates/ui-egui/src/math_preview.rs:329–334`.

   A small PDF can declare an enormous page, for example a `/MediaBox [0 0 100000 100000]`. It passes the 32 MiB file check and reaches rasterization at display scale. Thumbnail limits are applied only **after decoding**, in `line_editor.rs:402–405`.

   This route runs before build approval. Bound page dimensions, raster pixel count, and decoded allocation before rendering; derive thumbnail scale from the page bounds.

8. **[medium] Obsolete jobs and textures accumulate.**  
   `crates/ui-egui/src/visual_assets.rs:52–60`, `:72–76`, `:101–102`, `:113–141`.

   Repeatedly edit a formula and move the caret outside it. Every distinct version can remain queued or cached; deleted formulas are not removed. Cancellation happens on folder changes, but figure workers never inspect their cancellation flag.

   Reconcile requests against the current document, prioritize current work, cancel obsolete jobs, and bound texture storage. The channel and UI-thread texture upload look sound; this is a lifecycle/resource problem.

9. **[medium] Page movement uses stale fold state and source-line steps.**  
   `crates/ui-egui/src/line_editor.rs:742–763`, `:1035–1039`, `:1097–1098`.

   Put a long equation between “Before” and “After,” leave it folded, then PageDown from “Before.” The loop moves through its zero-height source lines without opening/reformatting the fold between steps. Its destination depends on hidden source-line count rather than the displayed page distance.

   Ordinary arrows also enter zero-height markup lines, which then appear as source. That may be intentional, but PageUp/PageDown should target visual distance and resolve the destination against current fold state.

10. **[medium] Inline formatting mishandles literal and multi-argument commands.**  
    `crates/ui-egui/src/visual.rs:140–146`, `:161–164`, `:342–359`.

    Concrete examples:

    - `\verb|a%b| tail` treats `%b| tail` as a comment.
    - `\href{https://example.com}{Example}` displays the URL followed by the label, rather than just the linked label.
    - `\url{https://example.com}` is monospaced but lacks the expected link underline.
    - `\unknown{a{b}c}` consumes only through the first closing brace, breaking raw preservation.

    `balanced_group` at `:536–551` also counts escaped braces: `\title{A \} B}` terminates too early. Use an escape-aware argument reader, and preserve unsupported syntax intact.

11. **[medium] Custom environments and lists are transformed without sufficient context.**  
    `crates/ui-egui/src/visual.rs:271–290`, `:715–727`.

    ```latex
    \begin{custom}
    \item Something
    \end{custom}
    ```

    This becomes quiet environment labels and a fabricated bullet, whereas the observed Overleaf behavior preserves the raw commands. Multiple list transitions on one line are also reduced to the first begin/end, producing incorrect depth and numbering. Preserve unsupported environments and recognize list tokens in order.

The path resolver at `visual_assets.rs:147–157` does correctly canonicalize paths and reject ordinary traversal and symlinks resolving outside the allowed folder. Formula execution is gated on build approval; the renderer disables shell escape and has a timeout. However, canonicalization and file opening are separate, leaving a filesystem race if a path component is replaced between them. I would describe this as a conditional containment weakness, not an ordinary `../` escape.

**Screenshot assessment.** The active `\section{Pictures}` source line is intentional and appropriate. Keeping Inter and the app’s dark surface is also an explicit V5 decision; matching Overleaf does not require abandoning the app’s typography or theme.

`visual-dark.png`

- [medium] Centered equation — the bright white card reads as a pasted miniature page against the dark editor — use a consistent math-block treatment with balanced padding, a theme-aware rendering option, and visible hover/selection states.
- [medium] Equation, table, and figure — their shared centered position feels detached from the left-aligned document flow, especially for the tiny table — establish consistent block alignment and spacing; align tables with text unless centering is requested.
- [medium] Label and reference chips — square fills resemble text selection, while `#sec:method` is squeezed beneath the heading — distinguish chips from selection using semantic tokens, modest padding, and clearer spacing.
- [low] Figure — the white thumbnail frame is visually stronger than the table and other document structure — soften the frame and apply a consistent asset-container style.

`visual-light.png`

- [medium] Formula — its card boundary nearly disappears, while the figure retains a conspicuous frame — use one coherent block-container treatment in both themes.
- [medium] Table and surrounding whitespace — the small table floats in a large horizontal gap, interrupting prose continuity — align it with the text flow and normalize block margins.
- [medium] Preamble bar — its large gray fill competes with document headings and resembles a broad selected region — use a dedicated disclosure treatment with clear hover, focus, and expanded states.
- [low] Gutter — folded ranges create unexplained number jumps — retain source numbers, but expose the folded range through a marker or tooltip.

`visual-untrusted-real-app.png`

- [high] Display and inline math — italic raw TeX such as `mc^{2}` looks partially typeset and can imply more fidelity than provided — identify the source fallback clearly and explain that rendered previews become available after build approval.
- [medium] Collapsed formula — there is no visible loading, unavailable, or failed status — provide distinct states and an accessible reason. This also addresses design-system §8’s loading/error requirement.
- [medium] Bullets and formula — discovery relies on clicking document content with little indication that it will expand into source — add restrained hover affordances and an accessible editing description.
- [low] Outline empty state — “We can’t find…” is readable but unnecessarily diagnostic — use a neutral “No sections in this file.”

The preamble bar is painted inside the editor rather than exposed as its own disclosure control (`line_editor.rs:1222–1229`). Its visual resemblance to Overleaf is successful, but it lacks the independent name, role, expanded state, focus, and keyboard activation required by design-system §§1 and 8. Clicking it can enter source through the editor; that does not provide disclosure semantics.

**The five most valuable next steps are:**

1. **Make transformations conservative.** Add lexical states and balanced parsing; preserve surrounding text and unsupported syntax; leave ambiguous or incomplete blocks as source.
2. **Make editing boundaries visible.** Fix selection across folds, add disclosure accessibility, and make PageUp/PageDown operate on displayed geometry.
3. **Repair asset invalidation.** Key formulas by dependencies, reload changed figures, retry repaired failures, and show loading/error states.
4. **Bound background work.** Limit decoding dimensions and memory, discard obsolete jobs, and cap cached textures.
5. **Close V5 with focused verification.** Add regression cases for these inputs, verify real Vietnamese IME inside opening/closing folds, and capture selection, focus, failure, and narrow-pane screenshots in both themes.

**Verdict: offer Visual as an explicitly experimental opt-in, while retaining Code as the dependable default.** The existing formatting-command/undo test is useful evidence, but normal-choice readiness needs trustworthy selection, conservative folding, and current previews.
