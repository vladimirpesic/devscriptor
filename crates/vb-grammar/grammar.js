/**
 * @file Visual Basic .NET grammar for tree-sitter
 * @license GPL-3.0-only
 *
 * The node names are those of tree-sitter-vb-dotnet (MIT, CodeAnt AI) where
 * both have the same construct.
 *
 * Line ends: a statement ends with its line, and a line goes on where a
 * statement cannot end yet (after an operator, a comma, an opening bracket or
 * an attribute). `_newline` is the scanner's, so it is there only where it may
 * end something; everywhere else a line end is white space.
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

const PREC = {
  lambda: -2,
  query: -1,
  or: 2,
  and: 3,
  not: 4,
  compare: 5,
  concat: 6,
  add: 7,
  mul: 8,
  unary: 9,
  pow: 10,
  await: 11,
  generic: 12,
  postfix: 13,
};

module.exports = grammar({
  name: 'vb_dotnet',

  externals: $ => [
    // The end of a line that ends a statement.
    $._newline,
    // The end of a line before one that goes on with a query (`Where …`).
    $._query_newline,
    $.xml_literal,
    // `End` alone, which ends the program and no block.
    $._end,
    // Never valid: tells the scanner that the parser recovers from an error.
    $._error_sentinel,
  ],

  extras: $ => [
    /[ \t\f\r\n\v\u00A0\u3000\uFEFF]/,
    $.comment,
    $.preprocessor_directive,
    $._line_continuation,
  ],

  word: $ => $.identifier,

  conflicts: $ => [
    // An auto-property and one whose accessors are on the next lines.
    [$.property_declaration],
    // A method without a body, as an abstract one, and one with it.
    [$.method_declaration],
    [$.constructor_declaration],
  ],

  rules: {
    source_file: $ => repeat(choice(
      $._terminator,
      $.option_statement,
      $.imports_statement,
      $.global_attribute_block,
      $.namespace_block,
      $.type_declaration,
    )),

    _terminator: $ => choice($._newline, ':'),

    option_statement: $ => seq(
      kw('Option'),
      choice(
        seq(choice(kw('Explicit'), kw('Strict'), kw('Infer')), optional(choice(kw('On'), kw('Off')))),
        seq(kw('Compare'), choice(kw('Binary'), kw('Text'))),
      ),
    ),

    imports_statement: $ => seq(
      kw('Imports'),
      commaSep1(choice(
        seq(optional(seq(field('alias', $.identifier), '=')), field('namespace', $.type)),
        $.xml_namespace,
      )),
    ),
    xml_namespace: _ => token(seq('<', /xmlns[^>]*/, '>')),

    // A dot-separated name of a namespace or a type.
    namespace_name: $ => prec.right(seq($.identifier, repeat(seq('.', $.identifier)))),

    namespace_block: $ => seq(
      kw('Namespace'),
      field('name', $.namespace_name),
      $._terminator,
      repeat(choice($._terminator, $.namespace_block, $.type_declaration)),
      kw('End'), kw('Namespace'),
    ),

    // ---- types ----

    type_declaration: $ => choice(
      $.class_block,
      $.module_block,
      $.structure_block,
      $.interface_block,
      $.enum_block,
      $.delegate_declaration,
    ),

    class_block: $ => typeBlock($, 'Class', $._members),
    module_block: $ => typeBlock($, 'Module', $._members),
    structure_block: $ => typeBlock($, 'Structure', $._members),
    interface_block: $ => typeBlock($, 'Interface', $._interface_members),

    _members: $ => repeat1(choice(
      $._terminator,
      seq(choice($.inherits_clause, $.implements_clause, $._member), $._terminator),
    )),
    _interface_members: $ => repeat1(choice(
      $._terminator,
      seq(choice(
        $.inherits_clause,
        $.type_declaration,
        $.event_declaration,
        alias($._method_signature, $.method_declaration),
        alias($._property_signature, $.property_declaration),
      ), $._terminator),
    )),

    inherits_clause: $ => seq(kw('Inherits'), commaSep1($.type)),
    implements_clause: $ => seq(kw('Implements'), commaSep1($.type)),

    enum_block: $ => seq(
      ...head($, 'Enum'),
      optional(seq(kw('As'), field('underlying_type', $.type))),
      $._terminator,
      repeat(choice($._terminator, seq($.enum_member, $._terminator))),
      kw('End'), kw('Enum'),
    ),
    enum_member: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('name', $.identifier),
      optional(seq('=', field('value', $.expression))),
    ),

    delegate_declaration: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      kw('Delegate'),
      choice(kw('Sub'), kw('Function')),
      field('name', $.identifier),
      optional($.type_parameters),
      field('parameters', optional($.parameter_list)),
      optional($._returns),
    ),

    type_parameters: $ => seq($._of_open, commaSep1($.type_parameter), ')'),
    type_parameter: $ => seq(
      optional(choice(kw('In'), kw('Out'))),
      field('name', $.identifier),
      optional(seq(kw('As'), choice(
        $.type_constraint,
        seq('{', commaSep1($.type_constraint), '}'),
      ))),
    ),
    type_constraint: $ => choice($.type, kw('Structure'), kw('Class'), kw('New')),
    // `(Of`, one token: a parenthesis before anything else opens arguments.
    _of_open: _ => token(/\([ \t\r\n]*of[ \t\r\n]/i),

    global_attribute_block: $ => seq(
      alias(token(/<[ \t]*(assembly|module)[ \t]*:/i), $.attribute_target),
      $.attribute,
      repeat(seq(',', optional(alias(token(/(assembly|module)[ \t]*:/i), $.attribute_target)), $.attribute)),
      '>',
    ),
    attribute_block: $ => seq('<', commaSep1($.attribute), '>'),
    attribute: $ => seq(
      field('name', $.namespace_name),
      optional($.type_argument_list),
      optional($.argument_list),
    ),

    modifiers: $ => repeat1($.modifier),
    modifier: _ => choice(...[
      'Public', 'Private', 'Protected', 'Friend', 'Shared', 'Shadows', 'Static',
      'Overloads', 'Overrides', 'Overridable', 'NotOverridable', 'MustOverride',
      'MustInherit', 'NotInheritable', 'Partial', 'Narrowing', 'Widening', 'Default',
      'ReadOnly', 'WriteOnly', 'WithEvents', 'Async', 'Iterator',
    ].map(kw)),

    // ---- members ----

    _member: $ => choice(
      $.type_declaration,
      $.const_declaration,
      $.field_declaration,
      $.method_declaration,
      alias($._declare_statement, $.method_declaration),
      alias($._operator_declaration, $.operator_declaration),
      $.constructor_declaration,
      $.property_declaration,
      $.event_declaration,
      alias($._custom_event, $.event_declaration),
    ),

    const_declaration: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      kw('Const'),
      commaSep1($._constant),
    ),
    _constant: $ => seq(
      field('name', $.identifier),
      optional($.as_clause),
      '=',
      field('value', $.expression),
    ),

    field_declaration: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      choice(
        seq(field('modifiers', $.modifiers), optional(kw('Dim'))),
        seq(kw('Dim'), field('modifiers', optional($.modifiers))),
      ),
      commaSep1($.variable_declarator),
    ),
    variable_declarator: $ => prec.right(seq(
      field('name', $.identifier),
      optional('?'),
      repeat($.array_rank_specifier),
      optional($.as_clause),
      optional(seq('=', field('initializer', $._value))),
    )),
    // `()`, `(,)`, and the bounds of `Dim a(5, 0 To 2)`.
    array_rank_specifier: $ => seq(
      '(',
      choice(repeat(','), commaSep1(seq($.expression, optional(seq(kw('To'), $.expression))))),
      ')',
    ),
    as_clause: $ => seq(kw('As'), choice(
      seq(repeat($.attribute_block), field('type', $.type)),
      $.new_expression,
    )),
    _returns: $ => seq(kw('As'), repeat($.attribute_block), field('return_type', $.type)),

    _signature: $ => seq(
      field('name', $.identifier),
      optional($.type_parameters),
      field('parameters', optional($.parameter_list)),
      optional($._returns),
      repeat(choice($.handles_clause, $.implements_member_clause)),
    ),
    handles_clause: $ => seq(kw('Handles'), commaSep1($.member_path)),
    implements_member_clause: $ => seq(kw('Implements'), commaSep1($.member_path)),
    // `IShape.Area`, `IList(Of T).Count`: a type and its member.
    member_path: $ => prec.right(seq(
      $.identifier,
      repeat(choice(seq('.', $.identifier), $.type_argument_list)),
    )),

    method_declaration: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      choice(
        seq(kw('Sub'), $._signature, optional(seq($._block, kw('End'), kw('Sub')))),
        seq(kw('Function'), $._signature, optional(seq($._block, kw('End'), kw('Function')))),
      ),
    ),
    _method_signature: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      choice(kw('Sub'), kw('Function')),
      $._signature,
    ),
    _declare_statement: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      kw('Declare'),
      optional(choice(kw('Ansi'), kw('Unicode'), kw('Auto'))),
      choice(kw('Sub'), kw('Function')),
      field('name', $.identifier),
      kw('Lib'), $.string_literal,
      optional(seq(kw('Alias'), $.string_literal)),
      field('parameters', optional($.parameter_list)),
      optional($._returns),
    ),
    _operator_declaration: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      kw('Operator'),
      field('name', $.operator_name),
      field('parameters', $.parameter_list),
      optional($._returns),
      $._block,
      kw('End'), kw('Operator'),
    ),
    operator_name: _ => choice(
      '+', '-', '*', '/', '\\', '^', '&', '=', '<>', '<', '>', '<=', '>=', '<<', '>>',
      ...['Not', 'IsTrue', 'IsFalse', 'And', 'Or', 'Xor', 'Mod', 'Like', 'CType'].map(kw),
    ),

    constructor_declaration: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      kw('Sub'), kw('New'),
      field('parameters', optional($.parameter_list)),
      optional(seq($._block, kw('End'), kw('Sub'))),
    ),

    property_declaration: $ => seq(
      ...propertyHead($),
      optional(seq(
        $._terminator,
        repeat(choice($._terminator, $.get_accessor, $.set_accessor)),
        kw('End'), kw('Property'),
      )),
    ),
    _property_signature: $ => seq(...propertyHead($)),
    get_accessor: $ => accessor($, 'Get'),
    set_accessor: $ => accessor($, 'Set'),

    event_declaration: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      kw('Event'),
      field('name', $.identifier),
      optional($.parameter_list),
      optional($.as_clause),
      optional($.implements_member_clause),
    ),
    _custom_event: $ => seq(
      repeat(field('attributes', $.attribute_block)),
      field('modifiers', optional($.modifiers)),
      kw('Custom'), kw('Event'),
      field('name', $.identifier),
      $.as_clause,
      optional($.implements_member_clause),
      $._terminator,
      repeat(choice($._terminator, $.add_handler_block, $.remove_handler_block, $.raise_event_block)),
      kw('End'), kw('Event'),
    ),
    add_handler_block: $ => accessor($, 'AddHandler'),
    remove_handler_block: $ => accessor($, 'RemoveHandler'),
    raise_event_block: $ => accessor($, 'RaiseEvent'),

    parameter_list: $ => seq('(', optional(commaSep1($.parameter)), ')'),
    parameter: $ => seq(
      repeat($.attribute_block),
      repeat(choice(kw('Optional'), kw('ByVal'), kw('ByRef'), kw('ParamArray'))),
      field('name', $.identifier),
      optional('?'),
      repeat($.array_rank_specifier),
      optional($.as_clause),
      optional(seq('=', field('default_value', $.expression))),
    ),

    // ---- names of types ----

    type: $ => $._type,
    _type: $ => choice(
      $.primitive_type,
      $.namespace_name,
      $.generic_type,
      $.array_type,
      $.nullable_type,
      $.tuple_type,
    ),
    generic_type: $ => prec.right(PREC.postfix, seq(
      $.namespace_name,
      $.type_argument_list,
      repeat(seq('.', $.namespace_name, optional($.type_argument_list))),
    )),
    array_type: $ => prec.right(PREC.postfix, seq(
      choice($.primitive_type, $.namespace_name, $.generic_type, $.nullable_type, $.tuple_type),
      repeat1(alias($._ranks, $.array_rank_specifier)),
    )),
    _ranks: _ => seq('(', repeat(','), ')'),
    nullable_type: $ => prec(PREC.postfix, seq(
      choice($.primitive_type, $.namespace_name, $.generic_type, $.tuple_type), '?',
    )),
    tuple_type: $ => seq('(', $._tuple_part, repeat1(seq(',', $._tuple_part)), ')'),
    _tuple_part: $ => choice($.type, seq(field('name', $.identifier), kw('As'), $.type)),
    primitive_type: _ => choice(...[
      'Boolean', 'Byte', 'SByte', 'Short', 'UShort', 'Integer', 'UInteger', 'Long', 'ULong',
      'Single', 'Double', 'Decimal', 'Char', 'String', 'Object', 'Date',
    ].map(kw)),
    type_argument_list: $ => choice(
      seq($._of_open, optional($.type), repeat(seq(',', optional($.type))), ')'),
      token(/\([ \t]*of\)/i),
    ),

    // ---- statements ----

    // What follows a line that opens a block.
    _block: $ => prec.right(seq($._terminator, repeat($._line))),
    _line: $ => choice(
      $._terminator,
      seq($.statement, $._terminator),
      $.label_statement,
    ),
    // The statements after `Then`, on its line.
    _inline: $ => prec.right(seq($.statement, repeat(seq(':', optional($.statement))))),

    label_statement: $ => prec(1, seq(field('label', choice($.identifier, $.integer_literal)), ':')),

    statement: $ => choice(
      $.dim_statement,
      $.local_constant,
      $.assignment_statement,
      $.compound_assignment_statement,
      $.call_statement,
      $.if_statement,
      $.select_case_statement,
      $.while_statement,
      $.do_statement,
      $.for_statement,
      $.for_each_statement,
      $.try_statement,
      $.with_statement,
      $.using_statement,
      $.sync_lock_statement,
      $.return_statement,
      $.exit_statement,
      $.continue_statement,
      $.throw_statement,
      $.goto_statement,
      $.on_error_statement,
      $.redim_statement,
      $.erase_statement,
      $.handler_statement,
      $.raise_event_statement,
      $.yield_statement,
      $.end_statement,
    ),

    dim_statement: $ => prec.right(seq(
      choice(kw('Dim'), seq(kw('Static'), optional(kw('Dim')))),
      commaSep1($.variable_declarator),
    )),
    local_constant: $ => prec.right(seq(kw('Const'), commaSep1($._constant))),

    assignment_statement: $ => seq(
      field('left', $.left_hand_side), '=', field('right', $._value),
    ),
    compound_assignment_statement: $ => seq(
      field('left', $.left_hand_side),
      field('operator', choice('+=', '-=', '*=', '/=', '\\=', '^=', '&=', '<<=', '>>=')),
      field('right', $.expression),
    ),
    left_hand_side: $ => prec(1, $._primary),

    call_statement: $ => choice(
      seq(kw('Call'), $.expression),
      alias($._primary, $.expression),
    ),

    if_statement: $ => choice(
      prec.right(seq(
        kw('If'), field('condition', $.expression), kw('Then'),
        field('then_branch', $._inline),
        optional(seq(kw('Else'), optional(field('else_branch', $._inline)))),
      )),
      seq(
        kw('If'), field('condition', $.expression), optional(kw('Then')),
        $._block,
        repeat($.elseif_clause),
        optional($.else_clause),
        kw('End'), kw('If'),
      ),
    ),
    elseif_clause: $ => seq(
      choice(kw('ElseIf'), seq(kw('Else'), kw('If'))),
      field('condition', $.expression), optional(kw('Then')), $._clause_block,
    ),
    else_clause: $ => seq(kw('Else'), $._clause_block),
    // As `_block`, but code may start on the line itself (`Case 1 : Return`).
    _clause_block: $ => $._block,

    select_case_statement: $ => seq(
      kw('Select'), optional(kw('Case')), field('selector', $.expression),
      repeat1($._terminator),
      repeat($.case_block),
      optional($.case_else_block),
      kw('End'), kw('Select'),
    ),
    case_block: $ => seq(kw('Case'), commaSep1($.case_clause), $._clause_block),
    case_else_block: $ => seq(kw('Case'), kw('Else'), $._clause_block),
    case_clause: $ => choice(
      $.expression,
      seq($.expression, kw('To'), $.expression),
      seq(optional(kw('Is')), $.relational_operator, $.expression),
    ),
    relational_operator: _ => choice('=', '<>', '<', '>', '<=', '>='),

    while_statement: $ => seq(
      kw('While'), field('condition', $.expression),
      $._block,
      kw('End'), kw('While'),
    ),
    do_statement: $ => seq(
      kw('Do'), optional($._loop_condition),
      $._block,
      kw('Loop'), optional($._loop_condition),
    ),
    _loop_condition: $ => seq(choice(kw('While'), kw('Until')), field('condition', $.expression)),

    for_statement: $ => seq(
      kw('For'),
      field('variable', $._primary),
      optional($.as_clause),
      '=', field('start', $.expression),
      kw('To'), field('end', $.expression),
      optional(seq(kw('Step'), field('step', $.expression))),
      $._block,
      $._next,
    ),
    for_each_statement: $ => seq(
      kw('For'), kw('Each'),
      field('variable', $._primary),
      optional($.as_clause),
      kw('In'), field('collection', $._value),
      $._block,
      $._next,
    ),
    _next: $ => prec.right(seq(kw('Next'), optional(commaSep1(alias($._primary, $.next_variable))))),

    try_statement: $ => seq(
      kw('Try'),
      $._block,
      repeat($.catch_block),
      optional($.finally_block),
      kw('End'), kw('Try'),
    ),
    catch_block: $ => seq(
      kw('Catch'),
      optional(seq(
        field('exception', $.identifier),
        optional(seq(kw('As'), field('type', $.type))),
      )),
      optional(seq(kw('When'), field('filter', $.expression))),
      $._clause_block,
    ),
    finally_block: $ => seq(kw('Finally'), $._clause_block),

    with_statement: $ => seq(
      kw('With'), field('target', $.expression), $._block, kw('End'), kw('With'),
    ),
    using_statement: $ => seq(
      kw('Using'),
      choice(
        commaSep1(alias($._resource, $.variable_declarator)),
        field('value', $.expression),
      ),
      $._block,
      kw('End'), kw('Using'),
    ),
    _resource: $ => prec(1, seq(
      field('name', $.identifier),
      choice(
        seq($.as_clause, optional(seq('=', field('initializer', $._value)))),
        seq('=', field('initializer', $._value)),
      ),
    )),
    sync_lock_statement: $ => seq(
      kw('SyncLock'), field('lock', $.expression), $._block, kw('End'), kw('SyncLock'),
    ),

    return_statement: $ => prec.right(seq(kw('Return'), optional($._value))),
    yield_statement: $ => seq(kw('Yield'), $.expression),
    exit_statement: _ => seq(kw('Exit'), choice(...[
      'Sub', 'Function', 'Property', 'Do', 'For', 'While', 'Select', 'Try',
    ].map(kw))),
    continue_statement: _ => seq(kw('Continue'), choice(kw('Do'), kw('For'), kw('While'))),
    throw_statement: $ => prec.right(seq(kw('Throw'), optional($.expression))),
    goto_statement: $ => seq(kw('GoTo'), field('label', choice($.identifier, $.integer_literal))),
    on_error_statement: $ => choice(
      seq(kw('On'), kw('Error'), choice(
        seq(kw('Resume'), kw('Next')),
        seq(kw('GoTo'), choice($.identifier, seq(optional('-'), $.integer_literal))),
      )),
      seq(kw('Resume'), optional(choice(kw('Next'), $.identifier))),
      seq(kw('Error'), $.expression),
    ),
    redim_statement: $ => prec.right(seq(
      kw('ReDim'), optional(kw('Preserve')), commaSep1(alias($._primary, $.expression)),
    )),
    erase_statement: $ => prec.right(seq(kw('Erase'), commaSep1(alias($._primary, $.expression)))),
    handler_statement: $ => seq(
      choice(kw('AddHandler'), kw('RemoveHandler')),
      field('event', $.expression), ',', field('handler', $.expression),
    ),
    raise_event_statement: $ => prec.right(seq(
      kw('RaiseEvent'), field('event', $.identifier), optional($.argument_list),
    )),
    end_statement: $ => choice($._end, kw('Stop')),

    preprocessor_directive: _ => token(
      /#[ \t]*(if|elseif|else|end|region|const|externalsource|externalchecksum|disable|enable|r|load)([^\w#\r\n][^\r\n]*)?/i,
    ),

    // ---- expressions ----

    expression: $ => choice(
      $._primary,
      $.unary_expression,
      $.binary_expression,
      $.type_of_expression,
      $.lambda_expression,
    ),

    // An expression, or a query, which only parentheses put in another one.
    _value: $ => choice($.expression, $.query_expression),

    // What a member, arguments or an assignment may follow.
    _primary: $ => choice(
      $.literal,
      $.identifier,
      alias($._contextual, $.identifier),
      $.primitive_type,
      $.parenthesized_expression,
      $.tuple_expression,
      $.member_access,
      $.generic_name,
      $.invocation,
      $.ternary_expression,
      $.new_expression,
      $.cast_expression,
      $.get_type_expression,
      $.array_literal,
      $.await_expression,
      $.xml_literal,
    ),
    // Words that are names but where they start something.
    _contextual: _ => choice(...['From', 'Aggregate', 'Group', 'Async', 'Iterator'].map(kw)),

    parenthesized_expression: $ => seq('(', $._value, ')'),
    tuple_expression: $ => seq('(', $.argument, repeat1(seq(',', $.argument)), ')'),
    array_literal: $ => seq('{', optional(commaSep1($.expression)), '}'),

    // `.Name` alone is a member of what the `With` around it names.
    member_access: $ => prec.left(PREC.postfix, seq(
      optional(field('object', alias($._primary, $.expression))),
      choice('.', '?.', '!', '...'),
      field('member', choice($.identifier, $.xml_name)),
    )),
    xml_name: _ => token(choice(/@[A-Za-z_][\w:.\-]*/, /@?<[A-Za-z_][\w:.\-]*>/)),

    generic_name: $ => prec(PREC.generic, seq(
      field('target', $._primary), $.type_argument_list,
    )),
    invocation: $ => prec.left(PREC.postfix, seq(
      field('target', $._primary),
      optional($.type_argument_list),
      optional('?'),
      field('arguments', $.argument_list),
    )),
    argument_list: $ => seq(
      '(', optional($.argument), repeat(seq(',', optional($.argument))), ')',
    ),
    argument: $ => choice(
      seq(optional(seq(field('name', $.identifier), ':=')), $._value),
      seq($.expression, kw('To'), $.expression),
    ),

    await_expression: $ => prec(PREC.await, seq(kw('Await'), alias($._primary, $.expression))),

    new_expression: $ => prec.right(PREC.generic, choice(
      seq(
        kw('New'),
        field('type', alias($._created, $.type)),
        optional($.argument_list),
        optional(choice(
          $.array_literal,
          alias($._ranked_literal, $.array_literal),
          $.with_initializer,
          $.object_initializers,
        )),
      ),
      seq(kw('New'), $.with_initializer),
    )),
    _created: $ => choice($.primitive_type, $.namespace_name, $.generic_type),
    // `() {1, 2}`, of `New Integer() {1, 2}` and `New Integer(5)() {…}`: one
    // token up to the brace, as only the brace tells the ranks from arguments.
    _ranked_literal: $ => seq(
      token(/\(,*\)[ \t\r\n_]*\{/), optional(commaSep1($.expression)), '}',
    ),
    with_initializer: $ => seq(
      kw('With'), '{', optional(commaSep1($.member_initializer)), '}',
    ),
    member_initializer: $ => choice(
      seq(optional(kw('Key')), '.', field('member', $.identifier), '=', field('value', $.expression)),
      seq(optional(kw('Key')), $.expression),
    ),
    object_initializers: $ => seq(kw('From'), $.array_literal),

    cast_expression: $ => seq(
      field('operator', alias(choice(kw('CType'), kw('DirectCast'), kw('TryCast')), $.cast_operator)),
      '(', field('value', $.expression), ',', field('type', $.type), ')',
    ),
    get_type_expression: $ => seq(kw('GetType'), '(', field('type', $.type), ')'),
    type_of_expression: $ => prec(PREC.compare, seq(
      kw('TypeOf'), field('value', alias($._primary, $.expression)),
      choice(kw('Is'), kw('IsNot')), field('type', $.type),
    )),

    ternary_expression: $ => prec(1, seq(
      kw('If'), '(',
      field('condition', $.expression), ',',
      field('true_branch', $.expression),
      optional(seq(',', field('false_branch', $.expression))),
      ')',
    )),

    unary_expression: $ => choice(
      prec(PREC.unary, seq(field('operator', choice('-', '+')), field('operand', $.expression))),
      prec(PREC.unary, seq(field('operator', kw('AddressOf')), field('operand', $.expression))),
      prec(PREC.not, seq(field('operator', kw('Not')), field('operand', $.expression))),
    ),

    binary_expression: $ => choice(...[
      [PREC.pow, '^'],
      [PREC.mul, choice('*', '/', '\\', kw('Mod'))],
      [PREC.add, choice('+', '-')],
      [PREC.concat, choice('&', '<<', '>>')],
      [PREC.compare, choice('=', '<>', '<', '>', '<=', '>=', kw('Is'), kw('IsNot'), kw('Like'))],
      [PREC.and, choice(kw('And'), kw('AndAlso'))],
      [PREC.or, choice(kw('Or'), kw('OrElse'), kw('Xor'))],
    ].map(([precedence, operator]) => prec.left(/** @type {number} */ (precedence), seq(
      field('left', $.expression), field('operator', operator), field('right', $.expression),
    )))),

    lambda_expression: $ => prec.right(PREC.lambda, seq(
      repeat(choice(kw('Async'), kw('Iterator'))),
      choice(
        seq(
          kw('Function'), $._lambda_parameters, optional($._returns),
          choice($._value, seq($._block, kw('End'), kw('Function'))),
        ),
        seq(
          kw('Sub'), $._lambda_parameters,
          choice(alias($._lambda_statement, $.statement), seq($._block, kw('End'), kw('Sub'))),
        ),
      ),
    )),
    // Of all statements, those that a line of a lambda has.
    _lambda_statement: $ => choice($._lambda_simple, alias($._lambda_if, $.if_statement)),
    _lambda_simple: $ => choice(
      $.assignment_statement,
      $.compound_assignment_statement,
      $.call_statement,
      $.throw_statement,
      $.handler_statement,
      $.raise_event_statement,
    ),
    _lambda_if: $ => prec.right(seq(
      kw('If'), field('condition', $.expression), kw('Then'),
      field('then_branch', alias($._lambda_simple, $.statement)),
    )),
    _lambda_parameters: $ => seq('(', optional(commaSep1($.lambda_parameter)), ')'),
    lambda_parameter: $ => seq(
      repeat(choice(kw('ByVal'), kw('ByRef'))),
      field('name', $.identifier),
      optional('?'),
      repeat($.array_rank_specifier),
      optional($.as_clause),
    ),

    // ---- queries ----

    // Each part is its words and what they are about; which part may follow
    // which is not told.
    query_expression: $ => prec.right(PREC.query, seq(
      $.from_clause,
      repeat(seq(optional($._query_newline), choice($.from_clause, $.join_clause, $.query_clause))),
    )),
    from_clause: $ => prec.right(PREC.query, seq(
      choice(kw('From'), kw('Aggregate')), commaSep1($.range_variable),
    )),
    join_clause: $ => prec.right(PREC.query, seq(
      optional(kw('Group')), kw('Join'), $.range_variable,
    )),
    range_variable: $ => seq(
      field('variable', $.identifier),
      optional('?'),
      optional($.as_clause),
      kw('In'),
      field('collection', $.expression),
    ),
    query_clause: $ => prec.right(PREC.query, choice(
      seq(
        choice(
          ...['Where', 'Select', 'Let', 'Group', 'By', 'On', 'Equals', 'Into'].map(kw),
          seq(choice(kw('Order'), kw('Group')), kw('By')),
          seq(choice(kw('Skip'), kw('Take')), optional(kw('While'))),
        ),
        commaSep1(choice(
          $.query_variable,
          seq($.expression, optional(choice(kw('Ascending'), kw('Descending')))),
        )),
      ),
      kw('Distinct'),
    )),
    query_variable: $ => prec(1, seq(
      field('variable', $.identifier), optional($.as_clause), '=', field('value', $.expression),
    )),

    // ---- literals ----

    literal: $ => choice(
      $.boolean_literal,
      $.integer_literal,
      $.floating_point_literal,
      $.string_literal,
      $.character_literal,
      $.date_literal,
      kw('Nothing'),
    ),
    boolean_literal: _ => choice(kw('True'), kw('False')),
    integer_literal: _ => token(choice(
      /\d[\d_]*(US|UI|UL|S|I|L|%|&)?/i,
      /&H[0-9A-F_]+(US|UI|UL|S|I|L|%|&)?/i,
      /&O[0-7_]+(US|UI|UL|S|I|L|%|&)?/i,
      /&B[01_]+(US|UI|UL|S|I|L|%|&)?/i,
    )),
    floating_point_literal: _ => token(choice(
      /\d[\d_]*\.\d[\d_]*(E[+-]?\d+)?[FRD!#@]?/i,
      /\.\d[\d_]*(E[+-]?\d+)?[FRD!#@]?/i,
      /\d[\d_]*E[+-]?\d+[FRD!#@]?/i,
      /\d[\d_]*[FRD!#@]/i,
    )),
    string_literal: $ => choice(
      token(seq('"', repeat(choice(/[^"]/, '""')), '"')),
      $.interpolated_string_literal,
    ),
    interpolated_string_literal: $ => seq(
      '$"',
      repeat(choice($._interpolated_text, $.interpolation)),
      token.immediate('"'),
    ),
    // Two tokens: a comment, which the text may look like, would win over one
    // that may go on after a brace.
    _interpolated_text: _ => choice(
      token.immediate(prec(1, /[^"{}]+/)),
      token.immediate(prec(1, /""|\{\{|\}\}/)),
    ),
    interpolation: $ => seq(
      token.immediate('{'),
      $.expression,
      optional(seq(',', $.expression)),
      optional(token(prec(1, /:([^}"]|"")+/))),
      '}',
    ),
    character_literal: _ => token(seq('"', choice(/[^"]/, '""'), '"', /[cC]/)),
    date_literal: _ => token(/#[ \t]*\d[0-9\/\-: \t]*([aApP][mM])?[ \t]*#/),

    identifier: _ => token(choice(
      /\[[\p{L}_][\p{L}\p{N}\p{M}_]*\]/,
      /[\p{L}_][\p{L}\p{N}\p{M}_]*[%@#$]?/,
    )),

    comment: _ => token(choice(
      /['\u2018\u2019][^\r\n]*/,
      /[rR][eE][mM]([ \t][^\r\n]*)?/,
    )),
    _line_continuation: _ => token(/_[ \t]*(['\u2018\u2019][^\r\n]*)?\r?\n/),
  },
});

/**
 * `word` in any case.
 * @param {string} word
 */
function kw(word) {
  return new RegExp(word, 'i');
}

/**
 * One or more of `rule`, with commas between them.
 * @param {RuleOrLiteral} rule
 */
function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)));
}

/**
 * What a type's declaration starts with, up to its name.
 * @param {GrammarSymbols<string>} $
 * @param {string} keyword
 */
function head($, keyword) {
  return [
    repeat(field('attributes', $.attribute_block)),
    field('modifiers', optional($.modifiers)),
    kw(keyword),
    field('name', $.identifier),
  ];
}

/**
 * `Class … End Class` and its like.
 * @param {GrammarSymbols<string>} $
 * @param {string} keyword
 * @param {RuleOrLiteral} members
 */
function typeBlock($, keyword, members) {
  return seq(
    ...head($, keyword),
    optional($.type_parameters),
    members,
    kw('End'), kw(keyword),
  );
}

/**
 * A property, up to the end of its first line.
 * @param {GrammarSymbols<string>} $
 */
function propertyHead($) {
  return [
    repeat(field('attributes', $.attribute_block)),
    field('modifiers', optional($.modifiers)),
    kw('Property'),
    field('name', $.identifier),
    field('parameters', optional($.parameter_list)),
    optional($.as_clause),
    optional(seq('=', field('initializer', $._value))),
    optional($.implements_member_clause),
  ];
}

/**
 * `Get … End Get` and its like.
 * @param {GrammarSymbols<string>} $
 * @param {string} keyword
 */
function accessor($, keyword) {
  return seq(
    repeat(field('attributes', $.attribute_block)),
    field('modifiers', optional($.modifiers)),
    kw(keyword),
    field('parameters', optional($.parameter_list)),
    $._block,
    kw('End'), kw(keyword),
  );
}
