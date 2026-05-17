; Capture method and constructor declarations.
; @method.decl = the whole declaration node (span, modifiers, params)
; @method.name = the identifier holding the method/constructor name

(method_declaration
  name: (identifier) @method.name) @method.decl

(constructor_declaration
  name: (identifier) @method.name) @method.decl
