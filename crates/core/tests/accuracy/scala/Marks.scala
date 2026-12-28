package shop

object Marks extends AnyRef with notes.Checks { // [[class Marks; implements Checks]]
  def stamp(text: String): String = text // [[function Marks.stamp]]
}

class Label(text: String) { // [[class Label]]
  def show(): String = text // [[function Label.show]]
}

object Label { // [[class Label]]
  def apply(text: String): Label = new Label(text) // [[function Label.apply; calls Label#1]]

  def blank(): Label = Label("") // [[function Label.blank; calls Label#2]]
}

case class Price(amount: Int) // [[class Price]]

class Scope(parent: Scope) { // [[class Scope]]
  def find(name: String): String = parent.find(name) // [[function Scope.find]]
}

object TopScope extends Scope(null) { // [[class TopScope; extends Scope]]
  override def find(name: String): String = name // [[function TopScope.find]]
}
