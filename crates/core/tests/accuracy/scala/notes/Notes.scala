package shop
package notes

import Marks.stamp

class Notes { // [[class Notes]]
  def scope: Scope = TopScope // [[function Notes.scope]]

  def write(text: String): Boolean = { // [[function Notes.write]]
    stamp(text) // [[calls Marks.stamp]]
    Marks.stamp(text) // [[calls Marks.stamp]]
    new Label(text).show() // [[calls Label#1; calls Label.show]]
    Label(text).show() // [[calls Label#2; calls Label.show]]
    Label.blank() // [[calls Label.blank]]
    Price(1) // [[calls Price]]
    scope.find(text) // [[calls Scope.find; reads Notes.scope]]
    Marks.isBlank(text) // [[calls Checks.isBlank]]
  }
}
