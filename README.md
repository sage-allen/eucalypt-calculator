# Eucalypt Calculator

![Example Image](example_image.png)

A keyboard-driven, interactive terminal calculator for Linux and Windows.

### Features
* Typical expressions `2 + 3 * (4 - 1)^2`, `17 % 5`, `sqrt(81)`, `sin(pi/2)`
* Define functions: `:def f(x) = x^2 + 2*x + 1` then `f(5)`, `:del f` to delete
* Degrees/radians support: `:deg` or `:rad`
* Basic plotting: `:plot sin(x); cos(x) [-2*pi..2*pi]`, `:graph hide`, `:graph show`
* Other features described by pressing `?`...

### How to run
With Rust 1.88 or later, run `cargo run --locked` or install with `cargo install --locked --path .` and launch `eucalypt`.

### Was AI used to help create this?
Yes. But not for the readme.

