; Nodes that contribute +1 to cyclomatic complexity.
; Structural nodes (if/for/while/do) also increment cognitive complexity
; by their nesting depth (computed in Rust via node.parent() chain).
; Non-structural nodes (catch/switch_label/ternary) add a flat +1 to cognitive.
[
  (if_statement)
  (for_statement)
  (enhanced_for_statement)
  (while_statement)
  (do_statement)
  (catch_clause)
  (switch_label)
  (ternary_expression)
] @complexity.node
