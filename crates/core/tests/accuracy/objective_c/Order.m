#import <Foundation/Foundation.h>

@interface Order : NSObject // [[class Order]]
@end

@implementation Order // [[class Order]]
- (BOOL)checkout { // [[function Order.checkout]]
    return [self validate]; // [[calls Order.validate]]
}

- (BOOL)validate { // [[function Order.validate]]
    return YES;
}

- (void)removeAllObjects { // [[function Order.removeAllObjects]]
}

- (NSString *)componentsJoinedByString:(NSString *)separator { // [[function Order.componentsJoinedByString]]
    return separator;
}
@end
