#import "Cart.h"

@interface Shelf : NSObject // [[class Shelf]]
@property (nonatomic, strong) Cart *current;
@property (nonatomic, copy) NSArray<Order *> *waiting;
- (Cart *)pick;
@end

@implementation Shelf // [[class Shelf]]
- (Cart *)pick { // [[function Shelf.pick]]
    return self.current;
}

- (void)sweep:(Order *)last { // [[function Shelf.sweep]]
    [self.current validate]; // [[calls Cart.validate]]
    [_current validate]; // [[calls Cart.validate]]
    [self.waiting[0] validate]; // [[calls Order.validate]]
    [last validate]; // [[calls Order.validate]]
    for (Order *each in self.waiting) {
        [each validate]; // [[calls Order.validate]]
    }
    Cart *picked = [self pick]; // [[calls Shelf.pick]]
    [picked validate]; // [[calls Cart.validate]]
    [[self pick] validate]; // [[calls Shelf.pick; calls Cart.validate]]
}
@end
