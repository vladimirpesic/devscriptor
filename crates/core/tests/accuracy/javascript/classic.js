var accepts = require('accepts');

function View(name) { // [[function View]]
  this.name = name;
}

View.prototype.lookup = function lookup(root) { // [[function View.lookup; reads View]]
  var resolve = root.resolve;
  resolve(root);
  return this.resolve(root); // [[calls View.resolve]]
};

View.prototype.resolve = function (root) { // [[function View.resolve; reads View]]
  return root;
};

var res = Object.create(null);

res.accepts = function () { // [[function res.accepts]]
  return accepts(this);
};

res.send = function send(body) { // [[function res.send]]
  this.accepts(); // [[calls res.accepts]]
  return body;
};

exports.render = function render(name) { // [[function render]]
  var view = new View(name); // [[calls View]]
  view.lookup('/'); // [[calls View.lookup]]
  return res.send(name); // [[calls res.send]]
};
exports.View = View; // [[reads View]]
