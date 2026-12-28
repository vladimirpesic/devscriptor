const service = require('./service');
const { View, render } = require('./classic');

function use(map) { // [[function use]]
  map.find('a');
  service.rate('de'); // [[calls rate]]
  service.describe('a'); // [[calls describe]]
  const view = new View('b'); // [[calls View]]
  view.resolve('/'); // [[calls View.resolve]]
  return render('b'); // [[calls render]]
}

use(new Map()); // [[calls use]]
