; Capture class, interface, enum, record, and annotation declarations.
; @class.decl  = the whole declaration node (used to determine kind + span)
; @class.name  = the identifier holding the simple class name

(class_declaration
  name: (identifier) @class.name) @class.decl

(interface_declaration
  name: (identifier) @class.name) @class.decl

(enum_declaration
  name: (identifier) @class.name) @class.decl

(record_declaration
  name: (identifier) @class.name) @class.decl

(annotation_type_declaration
  name: (identifier) @class.name) @class.decl
