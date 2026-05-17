; Capture the package name of a compilation unit.
; Matches both simple (identifier) and qualified (scoped_identifier) names.
(package_declaration
  (scoped_identifier) @package.name)

(package_declaration
  (identifier) @package.name)
