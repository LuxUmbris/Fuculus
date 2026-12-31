; Where two rules match one word, the rule rooted higher in the syntax tree wins,
; so each call rule excludes the names that belong to another colour.

(type_identifier) @type
(primitive_type) @type.builtin
(field_identifier) @property

((identifier) @constant (#match? @constant "^[A-Z][A-Z0-9_]+$"))
; A capitalised name with a lowercase letter, used as a value, is an enum variant.
((identifier) @enum (#match? @enum "^[A-Z][A-Za-z0-9]*[a-z][A-Za-z0-9]*$|^[A-Z][a-z0-9]*$"))
(enum_variant name: (identifier) @enum)

; The part before `::` is a type, as are capitalised imports.
((scoped_identifier path: (identifier) @type) (#match? @type "^[A-Z]"))
((scoped_identifier path: (scoped_identifier name: (identifier) @type)) (#match? @type "^[A-Z]"))
((scoped_type_identifier path: (identifier) @type) (#match? @type "^[A-Z]"))
((scoped_type_identifier path: (scoped_identifier name: (identifier) @type)) (#match? @type "^[A-Z]"))
((use_declaration argument: (scoped_identifier name: (identifier) @type)) (#match? @type "^[A-Z][A-Za-z0-9]*[a-z]"))
((use_list (identifier) @type) (#match? @type "^[A-Z][A-Za-z0-9]*[a-z]"))
((use_list (scoped_identifier name: (identifier) @type)) (#match? @type "^[A-Z][A-Za-z0-9]*[a-z]"))

; Patterns such as `Some(x)` and `Shape::Circle { .. }`.
((tuple_struct_pattern type: (identifier) @enum) (#match? @enum "^[A-Z]"))
(tuple_struct_pattern type: (scoped_identifier name: (identifier) @enum))
(struct_pattern type: (scoped_type_identifier name: (type_identifier) @enum))

; Constructors: new, default, from, with_*, new_*
((call_expression function: (identifier) @constructor) (#match? @constructor "^(new|default|from|new_\\w+|with_\\w+)$"))
((call_expression function: (scoped_identifier name: (identifier) @constructor)) (#match? @constructor "^(new|default|from|new_\\w+|with_\\w+)$"))
((generic_function function: (scoped_identifier name: (identifier) @constructor)) (#match? @constructor "^(new|default|from|new_\\w+|with_\\w+)$"))
((function_item name: (identifier) @constructor) (#match? @constructor "^(new|default|from|new_\\w+|with_\\w+)$"))

; Other functions. Capitalised "calls" are tuple variants, handled above.
((call_expression function: (identifier) @function) (#match? @function "^[a-z_]") (#not-match? @function "^(new|default|from|new_\\w+|with_\\w+)$"))
((call_expression function: (scoped_identifier name: (identifier) @function)) (#match? @function "^[a-z_]") (#not-match? @function "^(new|default|from|new_\\w+|with_\\w+)$"))
(call_expression function: (field_expression field: (field_identifier) @function))
((generic_function function: (identifier) @function) (#match? @function "^[a-z_]"))
((generic_function function: (scoped_identifier name: (identifier) @function)) (#match? @function "^[a-z_]") (#not-match? @function "^(new|default|from|new_\\w+|with_\\w+)$"))
(generic_function function: (field_expression field: (field_identifier) @function))
((function_item name: (identifier) @function) (#not-match? @function "^(new|default|from|new_\\w+|with_\\w+)$"))
(function_signature_item name: (identifier) @function)

; Macros
(macro_invocation macro: (identifier) @preproc "!" @preproc)
(macro_invocation macro: (scoped_identifier name: (identifier) @preproc) "!" @preproc)
(macro_definition name: (identifier) @preproc)

(integer_literal) @number
(float_literal) @number
(boolean_literal) @boolean
