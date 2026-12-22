- **A join whose branches carry different refinements, each implying the expected one, is accepted in edition 0.3 and later** (#2766, ADR 0103 amendment of 2026-12-08). Each branch is proven against the expected type under its own path, function types position by position, where the whole join was refused before. Editions 0.1 and 0.2 are unchanged.
editions: 0.3, 0.4, 0.5
kind: looser
