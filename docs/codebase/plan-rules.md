# Rules of planning

- every plan starts with plain language: what changes, which files, why. explain the behavior and data flow first so intent can be judged before any code is read.
- split the work into the smallest reviewable slices. each slice is one behavior with its own verification (tests/checks) and lists the files it touches.
- flag complexity up front: any new type, helper, or abstraction, and any rework of an existing flow, is named in the plan and agreed before code is written. new types and helpers must enforce a real rule or share real logic, never exist speculatively.
- implement one slice at a time and stop for the user to read it before starting the next. passing checks is not the finish line — a slice is done when the user has read and understood the diff.
