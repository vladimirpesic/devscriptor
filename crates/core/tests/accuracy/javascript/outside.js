var request = require('supertest')
  , pad = require('left-pad');

describe('the shop', function () {
  it('answers', function () {
    request('/cart').expect(200);
    pad('a');
  });
});
